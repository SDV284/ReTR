import { useEffect, useMemo, useRef, useState } from "react";
import { plural, t } from "../../i18n";
import type { SceneSummary } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { IconChevronDown, IconChevronLeft, IconChevronRight } from "../common/Icons";
import { ProgressBar } from "../common/parts";

const labelName = (s: SceneSummary) => s.scene_label ?? t("Вне меток");
const lines = (n: number) => plural(n, "реплика|реплики|реплик");

/** Подпись помещается, если метка занимает хотя бы такую долю файла. */
const MIN_SHARE = 0.07;

/** Метки файла в масштабе, как размерная линия на чертеже. */
export function LabelRuler({ fileId }: { fileId: number }) {
  const scenes = useRetrStore((s) => s.scenes);
  const file = useRetrStore((s) => s.project?.files.find((f) => f.id === fileId));
  const overview = useRetrStore((s) => s.project?.overview);
  const loadScenes = useRetrStore((s) => s.loadScenes);
  const current = useRetrStore((s) => s.selectedSceneLabel);
  const selectFile = useRetrStore((s) => s.selectFile);

  useEffect(() => {
    void loadScenes();
  }, [overview, loadScenes]);

  const labels = useMemo(
    () => scenes.filter((s) => s.file_id === fileId && s.total_entries > 0),
    [scenes, fileId],
  );
  if (!file || labels.length === 0) return null;

  const at = labels.findIndex((s) => s.scene_label === current);
  // Повторное нажатие на выбранную метку возвращает весь файл.
  const pick = (s: SceneSummary) =>
    void selectFile(fileId, s.scene_label === current ? undefined : s.scene_label);

  if (labels.length === 1 && labels[0].scene_label === null) {
    return (
      <div className="ruler is-dense">
        <div className="ruler-head">
          <strong>{t("Весь файл")}</strong>
          <small>
            {t("меток нет,")} {lines(file.total_entries)}
          </small>
        </div>
        <div className="ruler-bars">
          <span aria-current="true">
            <ProgressBar progress={file.progress} />
          </span>
        </div>
      </div>
    );
  }

  const total = labels.reduce((n, s) => n + s.total_entries, 0);
  const roomy = labels.length <= 8 && labels.every((s) => s.total_entries / total >= MIN_SHARE);

  if (roomy) {
    return (
      <nav className="ruler" aria-label={t("Метки файла")}>
        {labels.map((s) => (
          <button
            key={labelName(s)}
            type="button"
            style={{ flex: `${s.total_entries} 1 0` }}
            aria-current={s.scene_label === current || undefined}
            title={`${labelName(s)}, ${lines(s.total_entries)}`}
            onClick={() => pick(s)}
            data-testid={`wb-scene-${fileId}-${s.scene_label ?? "__global__"}`}
          >
            <span>
              {labelName(s)}
              <small>{s.total_entries}</small>
            </span>
            <ProgressBar progress={s.progress} />
          </button>
        ))}
      </nav>
    );
  }

  const step = (d: number) => {
    const next = labels[at < 0 ? (d > 0 ? 0 : labels.length - 1) : at + d];
    if (next) void selectFile(fileId, next.scene_label);
  };

  return (
    <nav className="ruler is-dense" aria-label={t("Метки файла")}>
      <div className="ruler-head">
        <LabelPicker
          labels={labels}
          current={at}
          onPick={(s) => void selectFile(fileId, s ? s.scene_label : undefined)}
        />
        <small>
          {at < 0
            ? t("меток {labels}, {lines}", {
                labels: labels.length,
                lines: lines(file.total_entries),
              })
            : t("метка {at} из {labels}, {lines}", {
                at: at + 1,
                labels: labels.length,
                lines: lines(labels[at].total_entries),
              })}
        </small>
        <button
          type="button"
          className="tool"
          disabled={at === 0}
          onClick={() => step(-1)}
          aria-label={t("Предыдущая метка")}
        >
          <IconChevronLeft size={14} />
        </button>
        <button
          type="button"
          className="tool"
          disabled={at === labels.length - 1}
          onClick={() => step(1)}
          aria-label={t("Следующая метка")}
        >
          <IconChevronRight size={14} />
        </button>
      </div>
      <div className="ruler-bars">
        {labels.map((s, i) => (
          <button
            key={labelName(s)}
            type="button"
            tabIndex={-1}
            style={{ flex: `${s.total_entries} 1 0` }}
            aria-current={i === at || undefined}
            aria-label={labelName(s)}
            title={`${labelName(s)}, ${lines(s.total_entries)}`}
            onClick={() => pick(s)}
          >
            <ProgressBar progress={s.progress} />
          </button>
        ))}
      </div>
    </nav>
  );
}

function LabelPicker({
  labels,
  current,
  onPick,
}: {
  labels: SceneSummary[];
  current: number;
  onPick: (label: SceneSummary | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    const outside = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", outside, true);
    return () => window.removeEventListener("mousedown", outside, true);
  }, [open]);

  const q = query.trim().toLowerCase();
  const found = labels.filter((s) => labelName(s).toLowerCase().includes(q));
  const pick = (label: SceneSummary | null) => {
    setOpen(false);
    onPick(label);
  };

  return (
    <div
      className="label-picker"
      ref={root}
      onKeyDown={(e) => {
        if (e.key === "Escape" && open) {
          e.stopPropagation();
          setOpen(false);
        }
      }}
    >
      <button type="button" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        <strong>{current < 0 ? t("Весь файл") : labelName(labels[current])}</strong>
        <IconChevronDown size={13} />
      </button>
      {open && (
        <div className="label-list">
          <input
            autoFocus
            aria-label={t("Найти метку")}
            placeholder={t("Найти метку")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && found[0]) pick(found[0]);
            }}
          />
          <div>
            {!q && (
              <button
                type="button"
                aria-current={current < 0 || undefined}
                onClick={() => pick(null)}
              >
                <span>{t("Весь файл")}</span>
              </button>
            )}
            {found.map((s) => (
              <button
                key={labelName(s)}
                type="button"
                aria-current={s === labels[current] || undefined}
                onClick={() => pick(s)}
              >
                <span>{labelName(s)}</span>
                <small>{s.total_entries}</small>
                <ProgressBar progress={s.progress} />
              </button>
            ))}
            {found.length === 0 && <p className="tool-note">{t("Такой метки нет.")}</p>}
          </div>
        </div>
      )}
    </div>
  );
}
