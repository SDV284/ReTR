import { t } from "../../i18n";
import type { CharacterCard, GlossaryTermInput } from "../../api/types";

export type BibleTab = "characters" | "glossary" | "rules";

export interface AddressingPair {
  id: number;
  target: string;
  form: string;
}

export interface CharDraft {
  isNew: boolean;
  originalTag: string;
  tag: string;
  original_name: string;
  translated_name: string;
  gender: string;
  speech_style: string;
  addressing: AddressingPair[];
  notes: string;
}

export interface GlossaryDraft {
  isNew: boolean;
  originalSource: string;
  source_term: string;
  target_term: string;
  case_sensitive: boolean;
  forbiddenText: string;
  notes: string;
}

let pairSeq = 1;
export interface FieldError {
  tab: BibleTab;
  itemKey: string;
  field: "tag" | "source_term" | "target_term";
  message: string;
}

export function charDraftsEqual(a: CharDraft, b: CharDraft): boolean {
  if (
    a.isNew !== b.isNew ||
    a.originalTag !== b.originalTag ||
    a.tag !== b.tag ||
    a.original_name !== b.original_name ||
    a.translated_name !== b.translated_name ||
    a.gender !== b.gender ||
    a.speech_style !== b.speech_style ||
    a.notes !== b.notes ||
    a.addressing.length !== b.addressing.length
  ) {
    return false;
  }
  for (let i = 0; i < a.addressing.length; i++) {
    if (
      a.addressing[i].target !== b.addressing[i].target ||
      a.addressing[i].form !== b.addressing[i].form
    ) {
      return false;
    }
  }
  return true;
}

export function glossaryDraftsEqual(a: GlossaryDraft, b: GlossaryDraft): boolean {
  return (
    a.isNew === b.isNew &&
    a.originalSource === b.originalSource &&
    a.source_term === b.source_term &&
    a.target_term === b.target_term &&
    a.case_sensitive === b.case_sensitive &&
    a.forbiddenText === b.forbiddenText &&
    a.notes === b.notes
  );
}

export function mapToPairs(map: Record<string, string>): AddressingPair[] {
  return Object.entries(map).map(([target, form]) => ({
    id: pairSeq++,
    target,
    form,
  }));
}

export function pairsToMap(pairs: AddressingPair[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const p of pairs) {
    const k = p.target.trim();
    const v = p.form.trim();
    if (k && v) out[k] = v;
  }
  return out;
}

export function charToDraft(c: CharacterCard): CharDraft {
  return {
    isNew: false,
    originalTag: c.tag,
    tag: c.tag,
    original_name: c.original_name,
    translated_name: c.translated_name,
    gender: c.gender ?? "",
    speech_style: c.speech_style ?? "",
    addressing: mapToPairs(c.addressing ?? {}),
    notes: c.notes ?? "",
  };
}

export function newEmptyCharDraft(tempKey: string): CharDraft {
  return {
    isNew: true,
    originalTag: tempKey,
    tag: "",
    original_name: "",
    translated_name: "",
    gender: "",
    speech_style: "",
    addressing: [],
    notes: "",
  };
}

export function glossaryToDraft(g: GlossaryTermInput): GlossaryDraft {
  return {
    isNew: false,
    originalSource: g.source_term,
    source_term: g.source_term,
    target_term: g.target_term,
    case_sensitive: g.case_sensitive,
    forbiddenText: g.forbidden.join(", "),
    notes: g.notes ?? "",
  };
}

export function newEmptyGlossaryDraft(tempKey: string): GlossaryDraft {
  return {
    isNew: true,
    originalSource: tempKey,
    source_term: "",
    target_term: "",
    case_sensitive: false,
    forbiddenText: "",
    notes: "",
  };
}

export function isCharModified(draft: CharDraft, orig?: CharacterCard): boolean {
  if (draft.isNew || !orig) return true;
  if (draft.tag.trim() !== orig.tag) return true;
  if (draft.original_name.trim() !== orig.original_name) return true;
  if (draft.translated_name.trim() !== orig.translated_name) return true;
  if ((draft.gender.trim() || null) !== (orig.gender ?? null)) return true;
  if ((draft.speech_style.trim() || null) !== (orig.speech_style ?? null)) return true;
  if ((draft.notes.trim() || null) !== (orig.notes ?? null)) return true;
  const nextAddr = pairsToMap(draft.addressing);
  const origAddr = orig.addressing ?? {};
  const nextKeys = Object.keys(nextAddr);
  const origKeys = Object.keys(origAddr);
  if (nextKeys.length !== origKeys.length) return true;
  for (const k of nextKeys) {
    if (nextAddr[k] !== origAddr[k]) return true;
  }
  return false;
}

export function isGlossaryModified(draft: GlossaryDraft, orig?: GlossaryTermInput): boolean {
  if (draft.isNew || !orig) return true;
  if (draft.source_term.trim() !== orig.source_term) return true;
  if (draft.target_term.trim() !== orig.target_term) return true;
  if (draft.case_sensitive !== orig.case_sensitive) return true;
  if ((draft.notes.trim() || null) !== (orig.notes ?? null)) return true;
  const nextForbidden = draft.forbiddenText
    .split(/[,\n]/)
    .map((s) => s.trim())
    .filter(Boolean);
  if (nextForbidden.length !== orig.forbidden.length) return true;
  for (let i = 0; i < nextForbidden.length; i++) {
    if (nextForbidden[i] !== orig.forbidden[i]) return true;
  }
  return false;
}

/** Имя для списков и заголовков: перевод, иначе оригинал, иначе тег. */
export function charTitle(draft: CharDraft): string {
  return (
    draft.translated_name.trim() ||
    draft.original_name.trim() ||
    draft.tag.trim() ||
    t("Новый персонаж")
  );
}

const GENDER_WORDS: Record<string, string[]> = {
  f: ["female", "woman", "ж", "жен", "женский", "она"],
  m: ["male", "man", "м", "муж", "мужской", "он"],
  nb: ["non-binary", "nonbinary", "neutral", "они"],
};

/** Агент пишет пол как умеет: «female», «ж», «она». Всё это один и тот же вариант. */
export function genderId(value: string): string {
  const word = value.trim().toLowerCase();
  const known = Object.entries(GENDER_WORDS).find(
    ([id, words]) => id === word || words.includes(word),
  );
  return known ? known[0] : value;
}

export type Address = "ты" | "вы";

/** «на «ты»», «ты», «на вы» → ты/вы. Остальное, например обращение по имени, остаётся текстом. */
export function parseAddress(form: string): Address | null {
  const bare = form
    .toLowerCase()
    .replace(/[«»„“”"'.]/g, "")
    .replace(/^\s*на\s+/, "")
    .trim();
  return bare === "ты" || bare === "вы" ? bare : null;
}

export function withAddress(
  pairs: AddressingPair[],
  target: string,
  form: string,
): AddressingPair[] {
  const at = pairs.findIndex((p) => p.target === target);
  if (at < 0) return form ? [...pairs, { id: pairSeq++, target, form }] : pairs;
  if (!form) return pairs.filter((_, i) => i !== at);
  return pairs.map((p, i) => (i === at ? { ...p, form } : p));
}
