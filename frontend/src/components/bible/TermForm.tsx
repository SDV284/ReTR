import type { RefObject } from "react";
import { SwitchRow } from "../common/parts";
import type { BibleDrafts } from "./useBibleDrafts";

export function TermForm({
  d,
  item,
}: {
  d: BibleDrafts;
  item: NonNullable<BibleDrafts["activeGlossary"]>;
}) {
  const { key, draft } = item;
  const error = d.fieldError?.tab === "glossary" && d.fieldError.itemKey === key ? d.fieldError : null;
  const field = (
    name: "source_term" | "target_term",
    label: string,
    ref: RefObject<HTMLInputElement>,
    testId: string,
  ) => (
    <label className="field">
      {label}
      <input
        ref={ref}
        value={draft[name]}
        aria-invalid={error?.field === name}
        onChange={(e) => d.updateGlossary(key, draft, { [name]: e.target.value })}
        data-testid={testId}
      />
      {error?.field === name && (
        <span className="field-error" role="alert" data-testid="bible-field-error">
          {error.message}
        </span>
      )}
    </label>
  );
  return (
    <>
      <h2>{draft.target_term.trim() || draft.source_term.trim() || "Новый термин"}</h2>
      <div className="field-pair">
        {field("source_term", "В оригинале", d.glossarySourceInputRef, "bible-term-source")}
        {field("target_term", "В переводе", d.glossaryTargetInputRef, "bible-term-target")}
      </div>
      <label className="field">
        Нельзя переводить как
        <input
          value={draft.forbiddenText}
          placeholder="Через запятую"
          onChange={(e) => d.updateGlossary(key, draft, { forbiddenText: e.target.value })}
          data-testid="bible-term-forbidden"
        />
      </label>
      <SwitchRow
        title="Учитывать регистр"
        checked={draft.case_sensitive}
        onChange={(on) => d.updateGlossary(key, draft, { case_sensitive: on })}
        testId="bible-term-case"
      />
      <label className="field">
        Заметки
        <textarea
          rows={2}
          value={draft.notes}
          placeholder="Когда так говорят"
          onChange={(e) => d.updateGlossary(key, draft, { notes: e.target.value })}
        />
      </label>
      <button
        type="button"
        className="btn is-quiet"
        onClick={() => void d.deleteGlossary(key, draft)}
        data-testid="bible-delete-term-btn"
      >
        Удалить термин
      </button>
    </>
  );
}
