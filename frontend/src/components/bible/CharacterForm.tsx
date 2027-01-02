import { useState } from "react";
import { type Msg, msg, t } from "../../i18n";
import { Segmented } from "../common/parts";
import {
  type Address,
  type CharDraft,
  charTitle,
  genderId,
  parseAddress,
  withAddress,
} from "./bibleDrafts";
import type { BibleDrafts } from "./useBibleDrafts";

const GENDERS = [
  { id: "f", label: msg("она") },
  { id: "m", label: msg("он") },
  { id: "nb", label: msg("они") },
  { id: "", label: msg("не указан") },
];

const ADDRESS: ReadonlyArray<{ id: Address; label: Msg }> = [
  // В базе обращение всегда русское: так его понимает агент при любом языке окна.
  { id: "ты", label: msg("ты") },
  { id: "вы", label: msg("вы") },
];

const PLAYER = "[player]";
/** Пока собеседников мало, видны все. Дальше только заполненные и список для добавления. */
const SHOW_ALL = 8;

export function CharacterForm({
  d,
  item,
}: {
  d: BibleDrafts;
  item: NonNullable<BibleDrafts["activeChar"]>;
}) {
  const { key, draft } = item;
  const set = (patch: Partial<CharDraft>) => d.updateChar(key, draft, patch);
  const tagError =
    d.fieldError?.tab === "characters" && d.fieldError.itemKey === key
      ? d.fieldError.message
      : null;
  const blank = draft.isNew && !draft.tag && !draft.translated_name && !draft.original_name;
  const gender = genderId(draft.gender);
  const genders = GENDERS.some((g) => g.id === gender)
    ? GENDERS
    : [...GENDERS, { id: gender, label: gender }];

  return (
    <>
      <h2>{charTitle(draft)}</h2>
      <div className="field-pair">
        <label className="field">
          {t("Имя в переводе")}
          <input
            autoFocus={blank}
            value={draft.translated_name}
            onChange={(e) => set({ translated_name: e.target.value })}
            data-testid="bible-char-translated"
          />
        </label>
        <label className="field">
          {t("Имя в оригинале")}
          <input
            value={draft.original_name}
            onChange={(e) => set({ original_name: e.target.value })}
            data-testid="bible-char-original"
          />
        </label>
        <label className="field">
          {t("Тег Ren’Py")}
          <input
            ref={d.charTagInputRef}
            value={draft.tag}
            aria-invalid={tagError !== null}
            onChange={(e) => set({ tag: e.target.value })}
            data-testid="bible-char-tag"
          />
          {tagError && (
            <span className="field-error" role="alert" data-testid="bible-field-error">
              {tagError}
            </span>
          )}
        </label>
        <div className="field">
          {t("Пол")}
          <Segmented
            label={t("Пол")}
            options={genders}
            value={gender}
            onChange={(next) => set({ gender: next })}
            testId={(id) => `bible-char-gender-${id || "none"}`}
          />
        </div>
      </div>
      <label className="field">
        {t("Характер и манера речи")}
        <textarea
          rows={2}
          value={draft.speech_style}
          placeholder={t("Как говорит, что скрывает, какие слова любит")}
          onChange={(e) => set({ speech_style: e.target.value })}
          data-testid="bible-char-style"
        />
      </label>
      <Addressing d={d} itemKey={key} draft={draft} />
      <label className="field">
        {t("Заметки")}
        <textarea
          rows={2}
          value={draft.notes}
          placeholder={t("Связи, важные детали")}
          onChange={(e) => set({ notes: e.target.value })}
          data-testid="bible-char-notes"
        />
      </label>
      <button
        type="button"
        className="btn is-quiet"
        onClick={() => void d.deleteChar(key, draft)}
        data-testid="bible-delete-char-btn"
      >
        {t("Удалить персонажа")}
      </button>
    </>
  );
}

function Addressing({ d, itemKey, draft }: { d: BibleDrafts; itemKey: string; draft: CharDraft }) {
  const [added, setAdded] = useState<string[]>([]);
  const others = [
    ...d.charItems
      .filter((c) => c.key !== itemKey && c.draft.tag.trim())
      .map((c) => ({ id: c.draft.tag.trim(), name: charTitle(c.draft), draft: c.draft })),
    { id: PLAYER, name: PLAYER, draft: null },
  ];
  // Агент мог записать собеседника по имени, а не по тегу.
  const ownerOf = (target: string) => {
    const needle = target.trim().toLowerCase();
    return others.find(
      (o) =>
        o.id.toLowerCase() === needle ||
        o.draft?.originalTag.toLowerCase() === needle ||
        o.draft?.original_name.trim().toLowerCase() === needle ||
        o.draft?.translated_name.trim().toLowerCase() === needle,
    );
  };
  const rows = draft.addressing.map((p) => ({
    target: p.target,
    name: ownerOf(p.target)?.name ?? p.target,
    owner: ownerOf(p.target)?.id,
    form: p.form,
  }));
  const free = others.filter((o) => !rows.some((r) => r.owner === o.id));
  const shown = others.length <= SHOW_ALL ? free : free.filter((o) => added.includes(o.id));
  const rest = free.filter((o) => !shown.includes(o));

  const set = (target: string, form: string) => {
    if (!added.includes(target)) setAdded([...added, target]);
    d.updateChar(itemKey, draft, { addressing: withAddress(draft.addressing, target, form) });
  };

  return (
    <section className="addressing" aria-label={t("Как обращается")}>
      <h3>{t("Как обращается")}</h3>
      {[...rows, ...shown.map((o) => ({ target: o.id, name: o.name, form: "" }))].map((r) => {
        const kind = parseAddress(r.form);
        return (
          <div key={r.target} data-testid={`bible-addr-${r.target}`}>
            <span className={r.form ? "" : "is-dim"}>{r.name}</span>
            <Segmented
              label={t("Обращение: {name}", { name: r.name })}
              options={ADDRESS}
              value={kind ?? ("" as Address)}
              onChange={(next) => set(r.target, next === kind ? "" : `на «${next}»`)}
            />
            <input
              value={kind ? "" : r.form}
              placeholder={t("или иначе")}
              aria-label={t("Обращение иначе: {name}", { name: r.name })}
              onChange={(e) => set(r.target, e.target.value)}
            />
          </div>
        );
      })}
      {rest.length > 0 && (
        <select
          className="input"
          value=""
          aria-label={t("Добавить собеседника")}
          onChange={(e) => setAdded([...added, e.target.value])}
          data-testid="bible-addr-add"
        >
          <option value="">{t("Добавить собеседника")}</option>
          {rest.map((o) => (
            <option key={o.id} value={o.id}>
              {o.name}
            </option>
          ))}
        </select>
      )}
    </section>
  );
}
