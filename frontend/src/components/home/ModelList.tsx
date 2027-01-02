import { useState } from "react";
import { t } from "../../i18n";
import { IconCheck, IconSync } from "../common/Icons";

export interface ModelOption {
  id: string;
  label: string;
  hint?: string | null;
  selected: boolean;
  disabled?: boolean;
  title?: string;
}

const SHOWN = 80;

/** Выбор модели подключения: поиск и список. */
export function ModelList({
  options,
  loading,
  error,
  emptyText,
  onPick,
  onRefresh,
  onClose,
  testId,
}: {
  options: ModelOption[];
  loading: boolean;
  error?: string | null;
  emptyText: string;
  onPick: (id: string) => void;
  onRefresh: () => void;
  onClose: () => void;
  testId: string;
}) {
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const found = options.filter((o) => !q || `${o.id} ${o.label}`.toLowerCase().includes(q));
  return (
    <section
      className="connection-panel bracket"
      aria-label={t("Выбор модели")}
      data-testid={testId}
    >
      <div className="card-head">
        <h3>{t("Модель")}</h3>
        <button
          type="button"
          className="tool"
          disabled={loading}
          onClick={onRefresh}
          title={t("Загрузить список заново")}
          aria-label={t("Загрузить список заново")}
        >
          <IconSync size={15} className={loading ? "is-spinning" : ""} />
        </button>
        <button type="button" className="btn is-quiet" onClick={onClose}>
          {t("Закрыть")}
        </button>
      </div>
      <label className="field">
        {t("Найти модель")}
        <input value={query} onChange={(e) => setQuery(e.target.value)} spellCheck={false} />
      </label>
      {error && (
        <p className="is-warning" role="alert">
          {error}
        </p>
      )}
      {loading && options.length === 0 ? (
        <p className="work-note" role="status">
          <i className="state-mark is-running" />

          {t("Загружаю список")}
        </p>
      ) : found.length === 0 ? (
        <p>{options.length === 0 ? emptyText : t("Такой модели нет в списке.")}</p>
      ) : (
        <div className="model-options">
          {found.slice(0, SHOWN).map((o) => (
            <button
              key={o.id}
              type="button"
              aria-pressed={o.selected}
              disabled={o.disabled}
              title={o.title ?? o.id}
              onClick={() => onPick(o.id)}
            >
              <span>{o.label}</span>
              {o.hint && <small>{o.hint}</small>}
              {o.selected && <IconCheck size={14} />}
            </button>
          ))}
          {found.length > SHOWN && (
            <p>
              {t("Показано")} {SHOWN} {t("из")} {found.length}
              {t(". Уточните поиск.")}
            </p>
          )}
        </div>
      )}
    </section>
  );
}
