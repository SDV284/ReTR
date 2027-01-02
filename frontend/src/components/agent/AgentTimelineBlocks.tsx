import { useEffect, useMemo, useState } from "react";
import { decimal, t, uiLanguage } from "../../i18n";
import { tb, tbNotices } from "../../i18n/backend";
import { type StreamBlock, useRetrStore } from "../../store/retr";
import { IconCheck, IconChevronDown, IconCopy } from "../common/Icons";
import { MarkdownMessage } from "./MarkdownMessage";
import { StepDetails } from "./StepDetails";
import { useModelLabel } from "./useModelLabel";
import {
  isStaging,
  mergeReads,
  runTotals,
  stepResult,
  stepTitle,
  type ToolStep,
} from "./workSteps";

export type RenderSegment =
  | { kind: "reasoning"; text: string; ms?: number }
  | { kind: "text"; text: string }
  | { kind: "tools"; tools: ToolStep[] };

export interface ParsedMessageTimeline {
  segments: RenderSegment[];
  durationMs: number | null;
  model: string | null;
  copyText: string;
}

/**
 * Разбирает `tool_calls_json` сообщения агента в хронологические сегменты
 * + метаданные ответа (`duration_ms`, `model`) и чистый текст финального ответа для копирования.
 */
export function parseMessageTimeline(
  content: string,
  toolCallsJson: string | null,
): ParsedMessageTimeline {
  let segments: RenderSegment[] = [];
  let durationMs: number | null = null;
  let model: string | null = null;

  if (toolCallsJson) {
    try {
      const parsed = JSON.parse(toolCallsJson);
      if (
        parsed &&
        typeof parsed === "object" &&
        parsed.version === 2 &&
        Array.isArray(parsed.blocks)
      ) {
        segments = groupStreamBlocks(parsed.blocks as StreamBlock[]);
        if (typeof parsed.duration_ms === "number" && Number.isFinite(parsed.duration_ms)) {
          durationMs = parsed.duration_ms;
        }
        if (typeof parsed.model === "string" && parsed.model.trim()) {
          model = parsed.model.trim();
        }
      } else if (Array.isArray(parsed) && parsed.length > 0) {
        segments = [{ kind: "tools", tools: parsed as ToolStep[] }];
        if (content.trim()) segments.push({ kind: "text", text: content });
      }
    } catch {
      // fallback below
    }
  }

  if (segments.length === 0 && content.trim()) {
    segments = [{ kind: "text", text: content }];
  }

  // Для копирования берём финальный текстовый ответ (последний text-сегмент), а если его нет — весь content.
  const lastSeg = segments[segments.length - 1];
  const copyText =
    lastSeg && lastSeg.kind === "text" && lastSeg.text.trim()
      ? lastSeg.text.trim()
      : content.trim();

  return { segments, durationMs, model, copyText };
}

export function parseMessageSegments(
  content: string,
  toolCallsJson: string | null,
): RenderSegment[] {
  return parseMessageTimeline(content, toolCallsJson).segments;
}

/**
 * Группирует соседние однотипные блоки (`reasoning`, `text`, `tool`) в хронологические сегменты.
 */
export function groupStreamBlocks(blocks: StreamBlock[]): RenderSegment[] {
  const segs: RenderSegment[] = [];
  for (const b of blocks) {
    if (b.type === "reasoning") {
      if (!b.text) continue;
      const last = segs[segs.length - 1];
      if (last && last.kind === "reasoning") {
        last.text += b.text;
        last.ms = (last.ms ?? 0) + (b.ms ?? 0);
      } else {
        segs.push({ kind: "reasoning", text: b.text, ms: b.ms });
      }
    } else if (b.type === "text") {
      if (!b.text) continue;
      const last = segs[segs.length - 1];
      if (last && last.kind === "text") {
        last.text += b.text;
      } else {
        segs.push({ kind: "text", text: b.text });
      }
    } else if (b.type === "tool") {
      const last = segs[segs.length - 1];
      if (last && last.kind === "tools") {
        last.tools.push(b);
      } else {
        segs.push({ kind: "tools", tools: [b] });
      }
    }
  }
  return segs;
}

export function formatDurationMs(ms: number | null | undefined): string | null {
  if (ms === null || ms === undefined || ms < 0) return null;
  const totalSec = Math.max(1, Math.round(ms / 1000));
  if (totalSec < 60) return t("{totalSec} с", { totalSec });
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return secs > 0 ? t("{mins} мин {secs} с", { mins, secs }) : t("{mins} мин", { mins });
}

/** Сколько длился шаг. Мгновенные шаги временем не подписываем. */
export function formatStepMs(ms: number | undefined): string | null {
  if (!ms || ms < 100) return null;
  if (ms < 950) return t("{seconds} с", { seconds: decimal(ms / 1000) });
  return formatDurationMs(ms);
}

export function formatTimestamp(unixSeconds: number | null | undefined): string | null {
  if (!unixSeconds || unixSeconds <= 0) return null;
  return new Date(unixSeconds * 1000).toLocaleTimeString(uiLanguage(), {
    hour: "2-digit",
    minute: "2-digit",
  });
}

async function copyTextToClipboard(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    // fallback below
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

/** Раскрытые журналы: переживают переход между экранами и чатами. */
const openLogs = new Set<string>();

function useOpenLog(key: string | undefined): [boolean, () => void] {
  const [open, setOpen] = useState(() => key !== undefined && openLogs.has(key));
  const toggle = () => {
    if (key !== undefined) {
      if (open) openLogs.delete(key);
      else openLogs.add(key);
    }
    setOpen(!open);
  };
  return [open, toggle];
}

/** Секунды с начала идущего хода. */
function useElapsed(startedAt: number | undefined): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (startedAt === undefined) return;
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [startedAt]);
  return startedAt === undefined ? 0 : Math.max(0, Math.floor((now - startedAt) / 1000));
}

function LiveSeconds({ startedAt }: { startedAt: number | undefined }) {
  const sec = useElapsed(startedAt);
  return sec > 0 ? <small>{formatDurationMs(sec * 1000)}</small> : null;
}

/** Рассуждение или промежуточный ответ: две строки, нажатие показывает целиком. */
function TextStep({
  text,
  thought,
  live,
  ms,
}: {
  text: string;
  thought: boolean;
  live: boolean;
  ms?: number;
}) {
  const [full, setFull] = useState(false);
  const cls = `step ${thought ? "is-thought" : "is-note"} ${live ? "is-live" : ""}`;
  const testId = thought ? "agent-reasoning-block" : undefined;
  if (live) {
    return (
      <div className={cls} data-testid={testId}>
        <span className="step-tail">
          <span>{text}</span>
        </span>
      </div>
    );
  }
  if (!thought && full) {
    return (
      <div className={cls}>
        <MarkdownMessage content={text} compact />
      </div>
    );
  }
  return (
    <button
      type="button"
      className={cls}
      aria-expanded={full}
      onClick={() => setFull((v) => !v)}
      data-testid={testId}
    >
      <span className={full ? "step-full" : "step-clip"}>{text.trim()}</span>
      <StepTime ms={ms} />
    </button>
  );
}

function StepTime({ ms }: { ms?: number }) {
  const time = formatStepMs(ms);
  return time && <small className="step-time">{time}</small>;
}

function useFileNames(): ReadonlyMap<number, string> {
  const files = useRetrStore((s) => s.project?.files);
  return useMemo(() => new Map((files ?? []).map((f) => [f.id, f.rel_tl_path])), [files]);
}

function ToolStepRow({
  step,
  live,
  files,
}: {
  step: ToolStep;
  live: boolean;
  files: ReadonlyMap<number, string>;
}) {
  const [open, setOpen] = useState(false);
  const failed = step.ok === false;
  const running = live && step.ok === undefined;
  const mark = running
    ? "state-mark is-running"
    : failed
      ? "step-cross"
      : isStaging(step)
        ? "state-mark is-staged"
        : "step-tick";
  const result = stepResult(step);
  const cls = `step ${failed ? "is-failed" : ""}`;
  const body = (
    <>
      <i className={mark} />
      <span>
        <span className="step-title">{stepTitle(step, live, files)}</span>
        {result && <span className="step-result">{result}</span>}
      </span>
      {!running && <StepTime ms={step.ms} />}
    </>
  );
  // У сообщений из прошлых версий подробностей нет, раскрывать там нечего.
  if (!step.info) {
    return (
      <div className={cls} title={failed && step.summary ? tb(step.summary) : undefined}>
        {body}
      </div>
    );
  }
  return (
    <>
      <button type="button" className={cls} aria-expanded={open} onClick={() => setOpen(!open)}>
        {body}
      </button>
      {open && <StepDetails step={step} />}
    </>
  );
}

function liveTitle(steps: RenderSegment[], files: ReadonlyMap<number, string>): string {
  const last = steps[steps.length - 1];
  if (last?.kind === "tools") {
    const running = last.tools.filter((t) => t.ok === undefined).pop();
    if (running) return stepTitle(running, true, files);
  }
  return t("Думаю");
}

function WorkLog({
  steps,
  live,
  startedAt,
  duration,
  logKey,
}: {
  steps: RenderSegment[];
  live: boolean;
  startedAt?: number;
  duration: string | null;
  logKey?: string;
}) {
  const [toggled, toggle] = useOpenLog(logKey);
  // Во время работы журнал открыт, потом сворачивается. Нажатие меняет это в обе стороны.
  const open = live ? !toggled : toggled;
  const totals = runTotals(steps.flatMap((s) => (s.kind === "tools" ? s.tools : [])));
  const lastIndex = steps.length - 1;
  const files = useFileNames();

  return (
    <section className={`work-log ${live ? "is-live" : ""}`} data-testid="agent-steps-collapse">
      <button
        type="button"
        className="work-head"
        aria-expanded={open}
        onClick={toggle}
        data-testid="agent-steps-summary"
      >
        {live && <i className="work-stripe is-running" />}
        <strong>{live ? liveTitle(steps, files) : t("Работал")}</strong>
        {live ? (
          <LiveSeconds startedAt={startedAt} />
        ) : (
          duration && <strong data-testid="msg-duration">{duration}</strong>
        )}
        {!live && totals.text && <small>{totals.text}</small>}
        {totals.failed > 0 && (
          <small className="is-warning">
            {totals.failed === 1
              ? t("один шаг не удался")
              : t("не удалось шагов: {failed}", { failed: totals.failed })}
          </small>
        )}
        <IconChevronDown size={13} className="work-caret" />
      </button>
      {open && steps.length > 0 && (
        <div className="work-steps">
          {steps.map((seg, i) =>
            seg.kind === "tools" ? (
              mergeReads(seg.tools).map((t, ti) => (
                <ToolStepRow key={t.id ?? `${i}-${ti}`} step={t} live={live} files={files} />
              ))
            ) : (
              <TextStep
                key={i}
                text={seg.text}
                thought={seg.kind === "reasoning"}
                live={live && i === lastIndex}
                ms={seg.kind === "reasoning" ? seg.ms : undefined}
              />
            ),
          )}
        </div>
      )}
    </section>
  );
}

interface AgentTimelineProps {
  segments: RenderSegment[];
  compact?: boolean;
  isStreaming?: boolean;
  startedAt?: number;
  durationMs?: number | null;
  createdAt?: number | null;
  model?: string | null;
  copyText?: string;
  /** По этому ключу журнал помнит, что его раскрыли. */
  logKey?: string;
}

/** Ответ агента: журнал работы одной строкой и под ним сам ответ. */
export function AgentTimeline({
  segments,
  compact = false,
  isStreaming = false,
  startedAt,
  durationMs = null,
  createdAt = null,
  model = null,
  copyText,
  logKey,
}: AgentTimelineProps) {
  const [copied, setCopied] = useState(false);
  const modelLabel = useModelLabel();

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(t);
  }, [copied]);

  const hasSteps = segments.some((s) => s.kind !== "text");
  const last = segments[segments.length - 1];
  const answer = hasSteps
    ? last?.kind === "text"
      ? last.text
      : ""
    : segments.map((s) => (s.kind === "text" ? s.text : "")).join("\n\n");
  const steps = hasSteps ? (last?.kind === "text" ? segments.slice(0, -1) : segments) : [];
  const toCopy = copyText ?? answer.trim();
  const duration = formatDurationMs(durationMs);
  const time = formatTimestamp(createdAt);
  // Пока ответ пишется, журнал уже не «думает»: внимание на тексте.
  const working = isStreaming && !answer;

  return (
    <div className={`reply ${compact ? "is-compact" : ""}`}>
      {(steps.length > 0 || working) && (
        <WorkLog
          steps={steps}
          live={working}
          startedAt={startedAt}
          duration={duration}
          logKey={logKey}
        />
      )}
      {answer && (
        <div className="agent-text">
          <MarkdownMessage content={tbNotices(answer)} compact={compact} />
        </div>
      )}
      {!isStreaming && toCopy && (
        <div className="reply-meta" data-testid="msg-agent-footer">
          <button
            type="button"
            onClick={() => {
              void copyTextToClipboard(toCopy).then((ok) => {
                if (ok) setCopied(true);
              });
            }}
            data-testid="msg-copy-btn"
          >
            {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
            {copied ? t("Скопировано") : t("Копировать")}
          </button>
          {time && <span data-testid="msg-timestamp">{time}</span>}
          {model && (
            <span title={model} data-testid="msg-model-label">
              {modelLabel(model)}
            </span>
          )}
          {steps.length === 0 && duration && <span data-testid="msg-duration">{duration}</span>}
        </div>
      )}
    </div>
  );
}
