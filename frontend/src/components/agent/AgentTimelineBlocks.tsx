import { useEffect, useState } from "react";
import type { StreamBlock } from "../../store/retr";
import { IconCheck, IconCopy, IconSparkles } from "../common/Icons";
import { MarkdownMessage } from "./MarkdownMessage";
import { useModelLabel } from "./useModelLabel";

interface ToolItem {
  id?: string;
  name: string;
  ok?: boolean;
  summary?: string;
}

export type RenderSegment =
  | { kind: "reasoning"; text: string }
  | { kind: "text"; text: string }
  | { kind: "tools"; tools: ToolItem[] };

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
      if (parsed && typeof parsed === "object" && parsed.version === 2 && Array.isArray(parsed.blocks)) {
        segments = groupStreamBlocks(parsed.blocks as StreamBlock[]);
        if (typeof parsed.duration_ms === "number" && Number.isFinite(parsed.duration_ms)) {
          durationMs = parsed.duration_ms;
        }
        if (typeof parsed.model === "string" && parsed.model.trim()) {
          model = parsed.model.trim();
        }
      } else if (Array.isArray(parsed) && parsed.length > 0) {
        segments = [{ kind: "tools", tools: parsed as ToolItem[] }];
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
      } else {
        segs.push({ kind: "reasoning", text: b.text });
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
  if (ms < 1000) return `${Math.max(1, Math.round(ms))} мс`;
  const totalSec = ms / 1000;
  if (totalSec < 60) {
    return `${totalSec < 10 ? totalSec.toFixed(1) : Math.round(totalSec)} с`;
  }
  const mins = Math.floor(totalSec / 60);
  const secs = Math.round(totalSec % 60);
  return secs > 0 ? `${mins} мин ${secs} с` : `${mins} мин`;
}

export function formatTimestamp(unixSeconds: number | null | undefined): string | null {
  if (!unixSeconds || unixSeconds <= 0) return null;
  try {
    const d = new Date(unixSeconds * 1000);
    return d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  } catch {
    return null;
  }
}

function pluralRu(n: number, one: string, few: string, many: string): string {
  const mod10 = n % 10;
  const mod100 = n % 100;
  if (mod10 === 1 && mod100 !== 11) return `${n} ${one}`;
  if (mod10 >= 2 && mod10 <= 4 && (mod100 < 12 || mod100 > 14)) return `${n} ${few}`;
  return `${n} ${many}`;
}

function summarizeIntermediateSteps(
  intermediate: RenderSegment[],
  isStreaming: boolean,
): string {
  let reasoningCount = 0;
  let toolCount = 0;
  let notesCount = 0;
  let runningToolName: string | null = null;

  for (const seg of intermediate) {
    if (seg.kind === "reasoning") {
      reasoningCount += 1;
    } else if (seg.kind === "tools") {
      toolCount += seg.tools.length;
      for (const t of seg.tools) {
        if (t.ok === undefined) runningToolName = t.name;
      }
    } else if (seg.kind === "text") {
      notesCount += 1;
    }
  }

  if (isStreaming) {
    if (runningToolName) {
      return `Выполняет ${runningToolName}…`;
    }
    const last = intermediate[intermediate.length - 1];
    if (last?.kind === "reasoning") {
      return toolCount > 0
        ? `Размышляет… (${pluralRu(toolCount, "действие", "действия", "действий")})`
        : "Размышляет…";
    }
  }

  const parts: string[] = [];
  if (reasoningCount > 0) {
    parts.push(reasoningCount === 1 ? "Рассуждение" : `Рассуждения (${reasoningCount})`);
  }
  if (toolCount > 0) {
    parts.push(pluralRu(toolCount, "действие", "действия", "действий"));
  }
  if (notesCount > 0) {
    parts.push(pluralRu(notesCount, "промежут. ответ", "промежут. ответа", "промежут. ответов"));
  }
  return parts.join(" · ") || "Ход агента";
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

interface AgentTimelineProps {
  segments: RenderSegment[];
  compact?: boolean;
  streamingFallback?: string;
  isStreaming?: boolean;
  durationMs?: number | null;
  createdAt?: number | null;
  model?: string | null;
  copyText?: string;
}

export function AgentTimeline({
  segments,
  compact = false,
  streamingFallback,
  isStreaming = false,
  durationMs = null,
  createdAt = null,
  model = null,
  copyText,
}: AgentTimelineProps) {
  const [copied, setCopied] = useState(false);
  const modelLabel = useModelLabel();

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 1800);
    return () => window.clearTimeout(t);
  }, [copied]);

  if (segments.length === 0 && streamingFallback) {
    return (
      <div className={`agent-text ${compact ? "compact" : ""}`} style={{ opacity: 0.72 }}>
        {streamingFallback}
      </div>
    );
  }

  // Если есть рассуждения или вызовы инструментов — прячем все промежуточные шаги
  // (рассуждения, инструменты, промежуточные реплики) в одну компактную раскрывающуюся строку,
  // а финальный текстовый ответ оставляем чистым на виду.
  const hasSteps = segments.some((s) => s.kind === "reasoning" || s.kind === "tools");
  let intermediate: RenderSegment[] = [];
  let finalTextSeg: { kind: "text"; text: string } | null = null;

  if (hasSteps) {
    const last = segments[segments.length - 1];
    if (last && last.kind === "text") {
      intermediate = segments.slice(0, -1);
      finalTextSeg = last;
    } else {
      intermediate = segments;
    }
  } else {
    const combined = segments
      .filter((s): s is { kind: "text"; text: string } => s.kind === "text")
      .map((s) => s.text)
      .join("\n\n");
    if (combined) {
      finalTextSeg = { kind: "text", text: combined };
    }
  }

  const effectiveCopyText =
    copyText !== undefined ? copyText : finalTextSeg ? finalTextSeg.text.trim() : "";
  const durLabel = formatDurationMs(durationMs);
  const timeLabel = formatTimestamp(createdAt);
  const stepsSummary = summarizeIntermediateSteps(intermediate, isStreaming);

  return (
    <div className="agent-timeline">
      {!compact && (
        <div className="msg-agent-head" data-testid="msg-agent-head">
          <IconSparkles size={14} className="msg-agent-ic" />
          <strong className="msg-agent-author">ReTR</strong>
          {model && (
            <span className="msg-meta-model" title={`Модель ответа: ${model}`} data-testid="msg-model-label">
              {modelLabel(model)}
            </span>
          )}
          {!isStreaming && durLabel && (
            <span className="msg-meta-item" title="Время генерации ответа" data-testid="msg-duration">
              {durLabel}
            </span>
          )}
          {!isStreaming && timeLabel && (
            <span className="msg-meta-item" title="Время ответа" data-testid="msg-timestamp">
              {timeLabel}
            </span>
          )}
          {!isStreaming && effectiveCopyText && (
            <button
              type="button"
              className={`icon-btn msg-copy-icon-btn ${copied ? "copied" : ""}`}
              onClick={() => {
                void copyTextToClipboard(effectiveCopyText).then((ok) => {
                  if (ok) setCopied(true);
                });
              }}
              title={copied ? "Скопировано" : "Копировать ответ"}
              aria-label={copied ? "Ответ скопирован" : "Копировать ответ"}
              data-testid="msg-copy-btn"
            >
              {copied ? <IconCheck size={13} /> : <IconCopy size={13} />}
            </button>
          )}
        </div>
      )}

      {intermediate.length > 0 && (
        <details className="agent-steps-collapse" data-testid="agent-steps-collapse">
          <summary className="agent-steps-summary" data-testid="agent-steps-summary">
            <span className={`status-dot ${isStreaming ? "busy" : "idle"}`} />
            <span className="agent-steps-label">{stepsSummary}</span>
            {!isStreaming && durLabel && <span className="agent-steps-dur">{durLabel}</span>}
            <span className="agent-steps-caret" aria-hidden="true">
              ▾
            </span>
          </summary>
          <div className="agent-steps-body">
            {intermediate.map((seg, idx) => {
              if (seg.kind === "reasoning") {
                return (
                  <div
                    key={`r-${idx}`}
                    className="agent-reasoning-block"
                    data-testid="agent-reasoning-block"
                  >
                    <div className="agent-reasoning-head">Рассуждение</div>
                    <div className="agent-reasoning-text">{seg.text}</div>
                  </div>
                );
              }
              if (seg.kind === "tools") {
                return (
                  <div key={`t-${idx}`} className="tool-strip">
                    {seg.tools.map((t, ti) => (
                      <span
                        key={t.id ?? `${idx}-${ti}`}
                        className={`tool-chip ${t.ok === false ? "err" : t.ok === undefined ? "running" : ""}`}
                        title={t.summary ?? t.name}
                      >
                        <span className="ok-mark">
                          {t.ok === undefined ? "…" : t.ok ? "✓" : "✕"}
                        </span>
                        <span className="tool-chip-name">{t.name}</span>
                        {!compact && t.summary ? (
                          <span className="tool-chip-sum">· {t.summary}</span>
                        ) : null}
                      </span>
                    ))}
                  </div>
                );
              }
              return (
                <div key={`it-${idx}`} className="agent-intermediate-text">
                  <MarkdownMessage content={seg.text} compact />
                </div>
              );
            })}
          </div>
        </details>
      )}

      {finalTextSeg && (
        <div className={`agent-text ${compact ? "compact" : ""}`}>
          <MarkdownMessage content={finalTextSeg.text} compact={compact} />
        </div>
      )}

      {compact && !isStreaming && (effectiveCopyText || durLabel || timeLabel || model) && (
        <div className="msg-agent-footer compact" data-testid="msg-agent-footer">
          {effectiveCopyText && (
            <button
              type="button"
              className={`msg-copy-btn ${copied ? "copied" : ""}`}
              onClick={() => {
                void copyTextToClipboard(effectiveCopyText).then((ok) => {
                  if (ok) setCopied(true);
                });
              }}
              title="Копировать ответ модели"
              data-testid="msg-copy-btn"
            >
              {copied ? "✓ Скопировано" : "Копировать"}
            </button>
          )}
          <div className="msg-agent-meta">
            {durLabel && (
              <span className="msg-meta-item" title="Время генерации ответа" data-testid="msg-duration">
                {durLabel}
              </span>
            )}
            {timeLabel && (
              <span className="msg-meta-item" title="Время ответа" data-testid="msg-timestamp">
                {timeLabel}
              </span>
            )}
            {model && (
              <span className="msg-meta-model" title={`Модель ответа: ${model}`} data-testid="msg-model-label">
                {modelLabel(model)}
              </span>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
