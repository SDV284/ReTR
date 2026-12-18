import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { BibleSaveBatch, CharacterCard } from "../../api/types";
import { makeProjectKey, useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import {
  IconCheck,
  IconClose,
  IconPlus,
  IconSearch,
  IconSparkles,
  IconTrash,
} from "../common/Icons";
import { useDialogKeys } from "../common/useDialogKeys";

type BibleTab = "characters" | "glossary" | "rules";

interface AddressingPair {
  id: number;
  target: string;
  form: string;
}

interface CharDraft {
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

interface GlossaryDraft {
  isNew: boolean;
  originalSource: string;
  source_term: string;
  target_term: string;
  case_sensitive: boolean;
  forbiddenText: string;
  notes: string;
}

let pairSeq = 1;
let newDraftSeq = 1;

interface FieldError {
  tab: BibleTab;
  itemKey: string;
  field: "tag" | "source_term" | "target_term";
  message: string;
}

function charDraftsEqual(a: CharDraft, b: CharDraft): boolean {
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

function glossaryDraftsEqual(a: GlossaryDraft, b: GlossaryDraft): boolean {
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

function mapToPairs(map: Record<string, string>): AddressingPair[] {
  return Object.entries(map).map(([target, form]) => ({
    id: pairSeq++,
    target,
    form,
  }));
}

function pairsToMap(pairs: AddressingPair[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (const p of pairs) {
    const k = p.target.trim();
    const v = p.form.trim();
    if (k && v) out[k] = v;
  }
  return out;
}

function charToDraft(c: CharacterCard): CharDraft {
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

function newEmptyCharDraft(tempKey: string): CharDraft {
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

function glossaryToDraft(g: {
  source_term: string;
  target_term: string;
  case_sensitive: boolean;
  forbidden: string[];
  notes: string | null;
}): GlossaryDraft {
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

function newEmptyGlossaryDraft(tempKey: string): GlossaryDraft {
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

function isCharModified(draft: CharDraft, orig?: CharacterCard): boolean {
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

function isGlossaryModified(
  draft: GlossaryDraft,
  orig?: {
    source_term: string;
    target_term: string;
    case_sensitive: boolean;
    forbidden: string[];
    notes: string | null;
  },
): boolean {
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

export function BibleEditor({ onRequestClose }: { onRequestClose?: () => void }) {
  const project = useRetrStore((s) => s.project);
  const bible = useRetrStore((s) => s.bible);
  const bibleInitialSpeaker = useRetrStore((s) => s.bibleInitialSpeaker);
  const loadBible = useRetrStore((s) => s.loadBible);
  const setBibleWritePolicy = useRetrStore((s) => s.setBibleWritePolicy);
  const deleteCharacter = useRetrStore((s) => s.deleteCharacter);
  const deleteGlossaryTerm = useRetrStore((s) => s.deleteGlossaryTerm);
  const saveBibleBatch = useRetrStore((s) => s.saveBibleBatch);
  const buildBibleWithAgent = useRetrStore((s) => s.buildBibleWithAgent);
  const setUiMode = useRetrStore((s) => s.setUiMode);
  const setBibleDrawerOpen = useRetrStore((s) => s.setBibleDrawerOpen);

  const [tab, setTab] = useState<BibleTab>("characters");
  const [search, setSearch] = useState("");
  const [charDrafts, setCharDrafts] = useState<Record<string, CharDraft>>({});
  const [selectedCharKey, setSelectedCharKey] = useState<string | null>(null);
  const [glossaryDrafts, setGlossaryDrafts] = useState<Record<string, GlossaryDraft>>({});
  const [selectedGlossaryKey, setSelectedGlossaryKey] = useState<string | null>(null);
  const [rulesDraft, setRulesDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [fieldError, setFieldError] = useState<FieldError | null>(null);

  const didInitSpeakerRef = useRef(false);
  const savingRef = useRef(false);
  const draftVersionRef = useRef(0);
  const charTagInputRef = useRef<HTMLInputElement>(null);
  const glossarySourceInputRef = useRef<HTMLInputElement>(null);
  const glossaryTargetInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!bible) void loadBible();
  }, [bible, loadBible]);

  // Auto-select speaker when opened from Workbench with a selected entry
  useEffect(() => {
    if (!bible || didInitSpeakerRef.current) return;
    didInitSpeakerRef.current = true;
    if (bibleInitialSpeaker) {
      const needle = bibleInitialSpeaker.trim().toLowerCase();
      const matched = bible.characters.find(
        (c) =>
          c.tag.toLowerCase() === needle ||
          c.original_name.toLowerCase() === needle ||
          c.translated_name.toLowerCase() === needle,
      );
      if (matched) {
        setTab("characters");
        setSelectedCharKey(matched.tag);
        return;
      }
    }
    if (bible.characters.length > 0 && selectedCharKey === null) {
      setSelectedCharKey(bible.characters[0].tag);
    }
    if (bible.glossary.length > 0 && selectedGlossaryKey === null) {
      setSelectedGlossaryKey(bible.glossary[0].source_term);
    }
  }, [bible, bibleInitialSpeaker, selectedCharKey, selectedGlossaryKey]);

  const charItems = useMemo(() => {
    const out: Array<{ key: string; draft: CharDraft; dirty: boolean }> = [];
    const origByTag = new Map((bible?.characters ?? []).map((c) => [c.tag, c]));
    for (const c of bible?.characters ?? []) {
      const d = charDrafts[c.tag] ?? charToDraft(c);
      out.push({ key: c.tag, draft: d, dirty: Boolean(charDrafts[c.tag] && isCharModified(d, c)) });
    }
    for (const [k, d] of Object.entries(charDrafts)) {
      if (d.isNew && !origByTag.has(k)) {
        out.push({ key: k, draft: d, dirty: true });
      }
    }
    return out;
  }, [bible?.characters, charDrafts]);

  const glossaryItems = useMemo(() => {
    const out: Array<{ key: string; draft: GlossaryDraft; dirty: boolean }> = [];
    const origBySource = new Map((bible?.glossary ?? []).map((g) => [g.source_term, g]));
    for (const g of bible?.glossary ?? []) {
      const d = glossaryDrafts[g.source_term] ?? glossaryToDraft(g);
      out.push({
        key: g.source_term,
        draft: d,
        dirty: Boolean(glossaryDrafts[g.source_term] && isGlossaryModified(d, g)),
      });
    }
    for (const [k, d] of Object.entries(glossaryDrafts)) {
      if (d.isNew && !origBySource.has(k)) {
        out.push({ key: k, draft: d, dirty: true });
      }
    }
    return out;
  }, [bible?.glossary, glossaryDrafts]);

  const effectiveRules = rulesDraft !== null ? rulesDraft : (bible?.style_rules_md ?? "");
  const rulesDirty = rulesDraft !== null && rulesDraft !== (bible?.style_rules_md ?? "");

  const dirtyChars = useMemo(() => charItems.filter((x) => x.dirty), [charItems]);
  const dirtyGlossary = useMemo(() => glossaryItems.filter((x) => x.dirty), [glossaryItems]);
  const isDirty = dirtyChars.length > 0 || dirtyGlossary.length > 0 || rulesDirty;

  const filteredChars = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return charItems;
    return charItems.filter(
      ({ draft }) =>
        draft.tag.toLowerCase().includes(q) ||
        draft.original_name.toLowerCase().includes(q) ||
        draft.translated_name.toLowerCase().includes(q) ||
        draft.speech_style.toLowerCase().includes(q),
    );
  }, [charItems, search]);

  const filteredGlossary = useMemo(() => {
    const q = search.trim().toLowerCase();
    if (!q) return glossaryItems;
    return glossaryItems.filter(
      ({ draft }) =>
        draft.source_term.toLowerCase().includes(q) ||
        draft.target_term.toLowerCase().includes(q) ||
        draft.forbiddenText.toLowerCase().includes(q),
    );
  }, [glossaryItems, search]);

  const activeChar = useMemo(() => {
    if (selectedCharKey) {
      const found = charItems.find((x) => x.key === selectedCharKey);
      if (found) return found;
    }
    return filteredChars[0] ?? charItems[0] ?? null;
  }, [charItems, filteredChars, selectedCharKey]);

  const activeGlossary = useMemo(() => {
    if (selectedGlossaryKey) {
      const found = glossaryItems.find((x) => x.key === selectedGlossaryKey);
      if (found) return found;
    }
    return filteredGlossary[0] ?? glossaryItems[0] ?? null;
  }, [glossaryItems, filteredGlossary, selectedGlossaryKey]);

  const updateCharField = (key: string, base: CharDraft, patch: Partial<CharDraft>) => {
    draftVersionRef.current += 1;
    if (fieldError?.tab === "characters") {
      setFieldError(null);
    }
    setCharDrafts((prev) => ({
      ...prev,
      [key]: { ...(prev[key] ?? base), ...patch },
    }));
  };

  const updateGlossaryField = (key: string, base: GlossaryDraft, patch: Partial<GlossaryDraft>) => {
    draftVersionRef.current += 1;
    if (fieldError?.tab === "glossary") {
      setFieldError(null);
    }
    setGlossaryDrafts((prev) => ({
      ...prev,
      [key]: { ...(prev[key] ?? base), ...patch },
    }));
  };

  const handleAddChar = () => {
    draftVersionRef.current += 1;
    const key = `__new_char_${newDraftSeq++}`;
    setFieldError(null);
    setCharDrafts((prev) => ({ ...prev, [key]: newEmptyCharDraft(key) }));
    setSelectedCharKey(key);
    setTab("characters");
    setSearch("");
  };

  const handleAddGlossary = () => {
    draftVersionRef.current += 1;
    const key = `__new_term_${newDraftSeq++}`;
    setFieldError(null);
    setGlossaryDrafts((prev) => ({ ...prev, [key]: newEmptyGlossaryDraft(key) }));
    setSelectedGlossaryKey(key);
    setTab("glossary");
    setSearch("");
  };

  const handleDeleteChar = async (key: string, draft: CharDraft) => {
    if (draft.isNew) {
      setCharDrafts((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
      setSelectedCharKey(null);
      return;
    }
    const choice = await useUiStore.getState().confirm({
      title: "Удалить карточку персонажа?",
      message: `Персонаж «${draft.translated_name || draft.original_name || draft.tag}» (${draft.tag}) будет удалён. Чекпоинт сохранит возможность отката.`,
      buttons: [
        { id: "delete", label: "Удалить", variant: "danger" },
        { id: "cancel", label: "Отмена" },
      ],
    });
    if (choice !== "delete") return;
    const ok = await deleteCharacter(draft.originalTag);
    if (ok) {
      setCharDrafts((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
      setSelectedCharKey(null);
    }
  };

  const handleDeleteGlossary = async (key: string, draft: GlossaryDraft) => {
    if (draft.isNew) {
      setGlossaryDrafts((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
      setSelectedGlossaryKey(null);
      return;
    }
    const choice = await useUiStore.getState().confirm({
      title: "Удалить термин из глоссария?",
      message: `Термин «${draft.source_term} → ${draft.target_term}» будет удалён, QA пересчитается.`,
      buttons: [
        { id: "delete", label: "Удалить", variant: "danger" },
        { id: "cancel", label: "Отмена" },
      ],
    });
    if (choice !== "delete") return;
    const ok = await deleteGlossaryTerm(draft.originalSource);
    if (ok) {
      setGlossaryDrafts((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
      setSelectedGlossaryKey(null);
    }
  };

  const focusFieldAfterRender = useCallback(
    (field: FieldError["field"]) => {
      window.setTimeout(() => {
        if (field === "tag") charTagInputRef.current?.focus();
        else if (field === "source_term") glossarySourceInputRef.current?.focus();
        else if (field === "target_term") glossaryTargetInputRef.current?.focus();
      }, 0);
    },
    [],
  );

  const reconcileSavedCharDrafts = useCallback(
    (savedEntries: Array<{ key: string; snapshot: CharDraft; savedTag: string }>) => {
      if (savedEntries.length === 0) return;
      const savedByOldKey = new Map(savedEntries.map((e) => [e.key, e]));
      setCharDrafts((prev) => {
        const next: Record<string, CharDraft> = {};
        for (const [k, cur] of Object.entries(prev)) {
          if (!savedByOldKey.has(k)) {
            next[k] = cur;
          }
        }
        for (const entry of savedEntries) {
          const cur = prev[entry.key];
          if (!cur) continue;
          if (charDraftsEqual(cur, entry.snapshot)) {
            continue;
          }
          // Пользователь продолжил редактировать карточку во время сохранения —
          // перепривязываем свежие правки к уже записанному ключу без перезаписи соседей при обмене.
          next[entry.savedTag] = {
            ...cur,
            isNew: false,
            originalTag: entry.savedTag,
          };
        }
        return next;
      });
      setSelectedCharKey((prev) => {
        if (!prev) return prev;
        const saved = savedByOldKey.get(prev);
        return saved ? saved.savedTag : prev;
      });
    },
    [],
  );

  const reconcileSavedGlossaryDrafts = useCallback(
    (savedEntries: Array<{ key: string; snapshot: GlossaryDraft; savedSource: string }>) => {
      if (savedEntries.length === 0) return;
      const savedByOldKey = new Map(savedEntries.map((e) => [e.key, e]));
      setGlossaryDrafts((prev) => {
        const next: Record<string, GlossaryDraft> = {};
        for (const [k, cur] of Object.entries(prev)) {
          if (!savedByOldKey.has(k)) {
            next[k] = cur;
          }
        }
        for (const entry of savedEntries) {
          const cur = prev[entry.key];
          if (!cur) continue;
          if (glossaryDraftsEqual(cur, entry.snapshot)) {
            continue;
          }
          next[entry.savedSource] = {
            ...cur,
            isNew: false,
            originalSource: entry.savedSource,
          };
        }
        return next;
      });
      setSelectedGlossaryKey((prev) => {
        if (!prev) return prev;
        const saved = savedByOldKey.get(prev);
        return saved ? saved.savedSource : prev;
      });
    },
    [],
  );

  const handleSaveAll = useCallback(async (): Promise<boolean> => {
    if (savingRef.current) return false;

    const failValidation = (err: FieldError): false => {
      setFieldError(err);
      setTab(err.tab);
      setSearch("");
      if (err.tab === "characters") setSelectedCharKey(err.itemKey);
      else if (err.tab === "glossary") setSelectedGlossaryKey(err.itemKey);
      useUiStore.getState().pushToast("warning", err.message);
      focusFieldAfterRender(err.field);
      return false;
    };

    // 1. Валидация обязательных полей до любых записей в БД
    for (const item of dirtyChars) {
      const tag = item.draft.tag.trim();
      if (!tag) {
        return failValidation({
          tab: "characters",
          itemKey: item.key,
          field: "tag",
          message: "Заполните тег Ren'Py у персонажа",
        });
      }
    }
    for (const item of dirtyGlossary) {
      if (!item.draft.source_term.trim()) {
        return failValidation({
          tab: "glossary",
          itemKey: item.key,
          field: "source_term",
          message: "Заполните оригинал термина",
        });
      }
      if (!item.draft.target_term.trim()) {
        return failValidation({
          tab: "glossary",
          itemKey: item.key,
          field: "target_term",
          message: "Заполните перевод термина",
        });
      }
    }

    // 2. Проверка коллизий ключей по всем карточкам (занятый ключ, дубли у новых карточек)
    // Обмен ключами (mira <-> ren) и цепочки переименований без повторов итоговых ключей разрешены.
    const charGroups = new Map<string, typeof charItems>();
    for (const item of charItems) {
      const tag = item.draft.tag.trim();
      if (!tag) continue;
      const list = charGroups.get(tag) ?? [];
      list.push(item);
      charGroups.set(tag, list);
    }
    for (const [tag, group] of charGroups) {
      if (group.length > 1) {
        const offending =
          group.find((x) => x.dirty && x.key === selectedCharKey) ??
          group.find((x) => x.dirty) ??
          group[0];
        return failValidation({
          tab: "characters",
          itemKey: offending.key,
          field: "tag",
          message: `Тег «${tag}» уже занят другой карточкой персонажа`,
        });
      }
    }

    const glossaryGroups = new Map<string, typeof glossaryItems>();
    for (const item of glossaryItems) {
      const src = item.draft.source_term.trim();
      if (!src) continue;
      const list = glossaryGroups.get(src) ?? [];
      list.push(item);
      glossaryGroups.set(src, list);
    }
    for (const [src, group] of glossaryGroups) {
      if (group.length > 1) {
        const offending =
          group.find((x) => x.dirty && x.key === selectedGlossaryKey) ??
          group.find((x) => x.dirty) ??
          group[0];
        return failValidation({
          tab: "glossary",
          itemKey: offending.key,
          field: "source_term",
          message: `Термин «${src}» уже существует в глоссарии`,
        });
      }
    }

    setFieldError(null);

    // Фиксируем снимок черновиков на момент начала записи, чтобы последующий ввод не затирался.
    const charsToSave = dirtyChars.map((item) => ({
      key: item.key,
      snapshot: { ...item.draft, addressing: item.draft.addressing.map((p) => ({ ...p })) },
      savedTag: item.draft.tag.trim(),
    }));
    const glossaryToSave = dirtyGlossary.map((item) => ({
      key: item.key,
      snapshot: { ...item.draft },
      savedSource: item.draft.source_term.trim(),
    }));
    const rulesSnapshot = rulesDirty && rulesDraft !== null ? rulesDraft : null;

    if (charsToSave.length === 0 && glossaryToSave.length === 0 && rulesSnapshot === null) {
      return true;
    }

    const batch: BibleSaveBatch = {
      characters: charsToSave.map(({ snapshot, savedTag }) => ({
        previous_tag: snapshot.isNew ? null : snapshot.originalTag,
        card: {
          tag: savedTag,
          original_name: snapshot.original_name.trim() || savedTag,
          translated_name:
            snapshot.translated_name.trim() || snapshot.original_name.trim() || savedTag,
          gender: snapshot.gender.trim() || null,
          speech_style: snapshot.speech_style.trim() || null,
          addressing: pairsToMap(snapshot.addressing),
          notes: snapshot.notes.trim() || null,
        },
      })),
      glossary: glossaryToSave.map(({ snapshot, savedSource }) => ({
        previous_source_term: snapshot.isNew ? null : snapshot.originalSource,
        term: {
          source_term: savedSource,
          target_term: snapshot.target_term.trim(),
          case_sensitive: snapshot.case_sensitive,
          forbidden: snapshot.forbiddenText
            .split(/[,\n]/)
            .map((s) => s.trim())
            .filter(Boolean),
          notes: snapshot.notes.trim() || null,
        },
      })),
      style_rules_md: rulesSnapshot,
    };

    savingRef.current = true;
    setSaving(true);
    try {
      const ok = await saveBibleBatch(batch);
      if (!ok) return false;

      reconcileSavedCharDrafts(charsToSave);
      reconcileSavedGlossaryDrafts(glossaryToSave);
      if (rulesSnapshot !== null) {
        setRulesDraft((prev) => (prev === rulesSnapshot ? null : prev));
      }
      return true;
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }, [
    charItems,
    glossaryItems,
    dirtyChars,
    dirtyGlossary,
    rulesDirty,
    rulesDraft,
    selectedCharKey,
    selectedGlossaryKey,
    saveBibleBatch,
    focusFieldAfterRender,
    reconcileSavedCharDrafts,
    reconcileSavedGlossaryDrafts,
  ]);

  const guardedClose = useCallback(async () => {
    if (!isDirty) {
      onRequestClose?.();
      return;
    }
    const choice = await useUiStore.getState().confirm({
      title: "Сохранить изменения в Библии?",
      message: "В карточках Библии есть несохранённые изменения.",
      buttons: [
        { id: "save", label: "Сохранить и закрыть", variant: "primary" },
        { id: "discard", label: "Закрыть без сохранения", variant: "danger" },
        { id: "stay", label: "Остаться" },
      ],
    });
    if (choice === "save") {
      const versionBeforeSave = draftVersionRef.current;
      const ok = await handleSaveAll();
      if (!ok) return;
      // Не закрывать окно, если во время сохранения пользователь внёс новые правки
      if (draftVersionRef.current === versionBeforeSave) {
        onRequestClose?.();
      }
    } else if (choice === "discard") {
      setCharDrafts({});
      setGlossaryDrafts({});
      setRulesDraft(null);
      setFieldError(null);
      onRequestClose?.();
    }
  }, [isDirty, handleSaveAll, onRequestClose]);

  // Expose guarded close via Escape handler when inside BibleDrawer
  useEffect(() => {
    const onEscape = (e: CustomEvent) => {
      e.preventDefault();
      void guardedClose();
    };
    window.addEventListener("retr:bible-request-close", onEscape as EventListener);
    return () => window.removeEventListener("retr:bible-request-close", onEscape as EventListener);
  }, [guardedClose]);

  const handleAutoBuild = async () => {
    if (isDirty) {
      const choice = await useUiStore.getState().confirm({
        title: "Запустить автосборку Библии?",
        message: "Есть несохранённые правки. Сохранить их перед запуском агента?",
        buttons: [
          { id: "save", label: "Сохранить и запустить", variant: "primary" },
          { id: "discard", label: "Запустить без сохранения" },
          { id: "cancel", label: "Отмена" },
        ],
      });
      if (choice === "cancel" || !choice) return;
      if (choice === "save") {
        const versionBeforeSave = draftVersionRef.current;
        const ok = await handleSaveAll();
        if (!ok) return;
        // Если во время ожидания записи пользователь ввёл новый текст — оставляем форму открытой
        // и откладываем запуск агента, чтобы не потерять свежие правки.
        if (draftVersionRef.current !== versionBeforeSave) {
          return;
        }
      }
    }
    setBibleDrawerOpen(false);
    setUiMode("agent");
    void buildBibleWithAgent();
  };

  if (!bible) {
    return <div className="hud-muted" style={{ padding: 20 }}>Загрузка Библии перевода…</div>;
  }

  return (
    <div className="bible-studio" data-testid="bible-editor">
      {/* Header */}
      <div className="studio-dlg-head">
        <div className="studio-dlg-title-group">
          <strong>Библия перевода</strong>
          {project && <span className="studio-dlg-sub">{project.name}</span>}
        </div>

        <div className="bible-head-controls">
          <div className="bible-policy-wrap" title="Права агента на запись в Библию">
            <span className="bible-policy-lbl">Агент:</span>
            <div className="m3-segmented" style={{ width: 170 }}>
              <button
                type="button"
                className={bible.write_policy === "checkpoint" ? "active" : ""}
                onClick={() => void setBibleWritePolicy("checkpoint")}
                data-testid="bible-policy-checkpoint"
              >
                Checkpoint
              </button>
              <button
                type="button"
                className={bible.write_policy === "read_only" ? "active" : ""}
                onClick={() => void setBibleWritePolicy("read_only")}
                data-testid="bible-policy-readonly"
              >
                Read-Only
              </button>
            </div>
          </div>

          <button
            type="button"
            className="m3-btn ghost sm"
            onClick={() => void handleAutoBuild()}
            title="Поручить агенту проанализировать первые сцены и заполнить Библию"
            data-testid="bible-autobuild-btn"
          >
            <IconSparkles size={12} /> Собрать
          </button>

          {onRequestClose && (
            <button
              type="button"
              className="icon-btn"
              onClick={() => void guardedClose()}
              aria-label="Закрыть Библию"
              data-testid="bible-close-btn"
            >
              <IconClose size={13} />
            </button>
          )}
        </div>
      </div>

      {/* Tabs */}
      <div className="bible-studio-tabs" role="tablist" aria-label="Разделы Библии">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "characters"}
          className={`bible-tab-btn ${tab === "characters" ? "sel" : ""}`}
          onClick={() => {
            setTab("characters");
            setSearch("");
          }}
          data-testid="bible-tab-characters"
        >
          Персонажи <span className="bible-tab-count">{charItems.length}</span>
          {dirtyChars.length > 0 && <i className="bible-dirty-dot" />}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "glossary"}
          className={`bible-tab-btn ${tab === "glossary" ? "sel" : ""}`}
          onClick={() => {
            setTab("glossary");
            setSearch("");
          }}
          data-testid="bible-tab-glossary"
        >
          Глоссарий <span className="bible-tab-count">{glossaryItems.length}</span>
          {dirtyGlossary.length > 0 && <i className="bible-dirty-dot" />}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "rules"}
          className={`bible-tab-btn ${tab === "rules" ? "sel" : ""}`}
          onClick={() => setTab("rules")}
          data-testid="bible-tab-rules"
        >
          Стиль
          {rulesDirty && <i className="bible-dirty-dot" />}
        </button>
      </div>

      {/* Body */}
      <div className="bible-studio-body">
        {tab === "characters" && (
          <>
            <div className="bible-list-pane">
              <div className="bible-search-box">
                <IconSearch size={13} />
                <input
                  type="text"
                  placeholder="Поиск персонажа…"
                  aria-label="Поиск в списке персонажей"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  data-testid="bible-search-input"
                />
              </div>

              <div className="bible-list-scroll" role="listbox" aria-label="Персонажи">
                {filteredChars.length === 0 ? (
                  <div className="hud-muted" style={{ padding: "10px 8px" }}>
                    {charItems.length === 0
                      ? "Персонажей пока нет."
                      : "Совпадений не найдено."}
                  </div>
                ) : (
                  filteredChars.map((item) => {
                    const isSel = activeChar?.key === item.key;
                    const displayTitle =
                      item.draft.translated_name ||
                      item.draft.original_name ||
                      item.draft.tag ||
                      "Новый персонаж";
                    return (
                      <button
                        key={item.key}
                        type="button"
                        role="option"
                        aria-selected={isSel}
                        className={`bible-list-item ${isSel ? "sel" : ""}`}
                        onClick={() => setSelectedCharKey(item.key)}
                        data-testid={`bible-char-item-${item.draft.tag || item.key}`}
                      >
                        <div className="bible-list-item-top">
                          <strong>{displayTitle}</strong>
                          {item.dirty && <i className="bible-dirty-dot" title="Не сохранено" />}
                        </div>
                        <small>
                          {item.draft.original_name || "—"}
                          {item.draft.tag ? ` · ${item.draft.tag}` : ""}
                        </small>
                      </button>
                    );
                  })
                )}
              </div>

              <button
                type="button"
                className="m3-btn ghost sm bible-add-btn"
                onClick={handleAddChar}
                data-testid="bible-add-char-btn"
              >
                <IconPlus size={12} /> Добавить персонажа
              </button>
            </div>

            <div className="bible-form-pane">
              {!activeChar ? (
                <div className="bible-empty-pane">
                  <p className="hud-muted">
                    Выберите персонажа слева или добавьте новую карточку. После генерации{" "}
                    <code>tl/</code> персонажи из AST подхватываются автоматически.
                  </p>
                  <button type="button" className="m3-btn primary sm" onClick={handleAddChar}>
                    <IconPlus size={12} /> Создать карточку
                  </button>
                </div>
              ) : (
                <>
                  <div className="bible-form-head">
                    <h3>
                      {activeChar.draft.translated_name ||
                        activeChar.draft.original_name ||
                        activeChar.draft.tag ||
                        "Новый персонаж"}
                    </h3>
                    <div className="bible-form-head-right">
                      <code className="hud-mono">
                        {charItems.findIndex((x) => x.key === activeChar.key) + 1} /{" "}
                        {charItems.length}
                      </code>
                      <button
                        type="button"
                        className="icon-btn"
                        title="Удалить персонажа"
                        aria-label="Удалить персонажа"
                        onClick={() => void handleDeleteChar(activeChar.key, activeChar.draft)}
                        data-testid="bible-delete-char-btn"
                      >
                        <IconTrash size={13} />
                      </button>
                    </div>
                  </div>

                  <div className="bible-fields-grid">
                    <label className="bible-field">
                      <span>Имя в переводе</span>
                      <input
                        className="m3-input"
                        value={activeChar.draft.translated_name}
                        placeholder="Напр. Сайори"
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, {
                            translated_name: e.target.value,
                          })
                        }
                        data-testid="bible-char-translated"
                      />
                    </label>
                    <label className="bible-field">
                      <span>Имя в оригинале</span>
                      <input
                        className="m3-input"
                        value={activeChar.draft.original_name}
                        placeholder="Напр. Sayori"
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, {
                            original_name: e.target.value,
                          })
                        }
                        data-testid="bible-char-original"
                      />
                    </label>
                    <label className="bible-field">
                      <span>Тег Ren&apos;Py</span>
                      <input
                        ref={charTagInputRef}
                        className={`m3-input ${
                          fieldError?.tab === "characters" &&
                          fieldError.itemKey === activeChar.key &&
                          fieldError.field === "tag"
                            ? "invalid"
                            : ""
                        }`}
                        aria-invalid={
                          fieldError?.tab === "characters" &&
                          fieldError.itemKey === activeChar.key &&
                          fieldError.field === "tag"
                        }
                        value={activeChar.draft.tag}
                        placeholder="Напр. s"
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, { tag: e.target.value })
                        }
                        data-testid="bible-char-tag"
                      />
                      {fieldError?.tab === "characters" &&
                        fieldError.itemKey === activeChar.key &&
                        fieldError.field === "tag" && (
                          <span
                            className="bible-field-error"
                            role="alert"
                            data-testid="bible-field-error"
                          >
                            {fieldError.message}
                          </span>
                        )}
                    </label>
                    <label className="bible-field">
                      <span>Пол</span>
                      <select
                        className="m3-select"
                        value={activeChar.draft.gender}
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, {
                            gender: e.target.value,
                          })
                        }
                        data-testid="bible-char-gender"
                      >
                        <option value="">Не указан</option>
                        <option value="f">Женский (f)</option>
                        <option value="m">Мужской (m)</option>
                        <option value="nb">Нейтральный (nb)</option>
                        {activeChar.draft.gender &&
                          !["f", "m", "nb"].includes(activeChar.draft.gender) && (
                            <option value={activeChar.draft.gender}>{activeChar.draft.gender}</option>
                          )}
                      </select>
                    </label>

                    <label className="bible-field full">
                      <span>Характер и манера речи</span>
                      <textarea
                        className="m3-textarea"
                        rows={3}
                        placeholder="Говорит коротко, живая разговорная речь, избегает пафоса…"
                        value={activeChar.draft.speech_style}
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, {
                            speech_style: e.target.value,
                          })
                        }
                        data-testid="bible-char-style"
                      />
                    </label>

                    {/* Structured addressing editor */}
                    <div className="bible-field full">
                      <div className="bible-subhead">
                        <span>Обращения к другим персонажам (ты / вы)</span>
                        <button
                          type="button"
                          className="m3-btn ghost sm"
                          onClick={() =>
                            updateCharField(activeChar.key, activeChar.draft, {
                              addressing: [
                                ...activeChar.draft.addressing,
                                { id: pairSeq++, target: "", form: "" },
                              ],
                            })
                          }
                          data-testid="bible-add-addressing-btn"
                        >
                          <IconPlus size={11} /> Добавить
                        </button>
                      </div>
                      {activeChar.draft.addressing.length === 0 ? (
                        <div className="hud-muted" style={{ fontSize: 11.5 }}>
                          Обращения не заданы. Добавьте пару «собеседник → обращение».
                        </div>
                      ) : (
                        <div className="bible-addr-list">
                          {activeChar.draft.addressing.map((pair, idx) => (
                            <div key={pair.id} className="bible-addr-row">
                              <input
                                className="m3-input"
                                placeholder="Собеседник (напр. mc)"
                                aria-label="Собеседник"
                                value={pair.target}
                                onChange={(e) => {
                                  const next = [...activeChar.draft.addressing];
                                  next[idx] = { ...pair, target: e.target.value };
                                  updateCharField(activeChar.key, activeChar.draft, {
                                    addressing: next,
                                  });
                                }}
                              />
                              <span className="bible-addr-arrow">→</span>
                              <input
                                className="m3-input"
                                placeholder="Обращение (напр. на «ты», по имени)"
                                aria-label="Форма обращения"
                                value={pair.form}
                                onChange={(e) => {
                                  const next = [...activeChar.draft.addressing];
                                  next[idx] = { ...pair, form: e.target.value };
                                  updateCharField(activeChar.key, activeChar.draft, {
                                    addressing: next,
                                  });
                                }}
                              />
                              <button
                                type="button"
                                className="icon-btn"
                                title="Удалить обращение"
                                aria-label="Удалить обращение"
                                onClick={() => {
                                  const next = activeChar.draft.addressing.filter(
                                    (_, i) => i !== idx,
                                  );
                                  updateCharField(activeChar.key, activeChar.draft, {
                                    addressing: next,
                                  });
                                }}
                              >
                                <IconClose size={11} />
                              </button>
                            </div>
                          ))}
                        </div>
                      )}
                    </div>

                    <label className="bible-field full">
                      <span>Заметки</span>
                      <textarea
                        className="m3-textarea"
                        rows={2}
                        placeholder="Дополнительные детали, родственные связи, особенности…"
                        value={activeChar.draft.notes}
                        onChange={(e) =>
                          updateCharField(activeChar.key, activeChar.draft, {
                            notes: e.target.value,
                          })
                        }
                        data-testid="bible-char-notes"
                      />
                    </label>
                  </div>
                </>
              )}
            </div>
          </>
        )}

        {tab === "glossary" && (
          <>
            <div className="bible-list-pane">
              <div className="bible-search-box">
                <IconSearch size={13} />
                <input
                  type="text"
                  placeholder="Поиск термина…"
                  aria-label="Поиск в глоссарии"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  data-testid="bible-search-input"
                />
              </div>

              <div className="bible-list-scroll" role="listbox" aria-label="Глоссарий">
                {filteredGlossary.length === 0 ? (
                  <div className="hud-muted" style={{ padding: "10px 8px" }}>
                    {glossaryItems.length === 0 ? "Глоссарий пуст." : "Совпадений не найдено."}
                  </div>
                ) : (
                  filteredGlossary.map((item) => {
                    const isSel = activeGlossary?.key === item.key;
                    return (
                      <button
                        key={item.key}
                        type="button"
                        role="option"
                        aria-selected={isSel}
                        className={`bible-list-item ${isSel ? "sel" : ""}`}
                        onClick={() => setSelectedGlossaryKey(item.key)}
                        data-testid={`bible-term-item-${item.draft.source_term || item.key}`}
                      >
                        <div className="bible-list-item-top">
                          <strong>{item.draft.source_term || "Новый термин"}</strong>
                          {item.dirty && <i className="bible-dirty-dot" title="Не сохранено" />}
                        </div>
                        <small>{item.draft.target_term || "—"}</small>
                      </button>
                    );
                  })
                )}
              </div>

              <button
                type="button"
                className="m3-btn ghost sm bible-add-btn"
                onClick={handleAddGlossary}
                data-testid="bible-add-term-btn"
              >
                <IconPlus size={12} /> Добавить термин
              </button>
            </div>

            <div className="bible-form-pane">
              {!activeGlossary ? (
                <div className="bible-empty-pane">
                  <p className="hud-muted">
                    Добавьте ключевые термины новеллы — детерминированный QA начнёт проверять их и
                    запрещённые кальки в каждом переводе.
                  </p>
                  <button type="button" className="m3-btn primary sm" onClick={handleAddGlossary}>
                    <IconPlus size={12} /> Добавить термин
                  </button>
                </div>
              ) : (
                <>
                  <div className="bible-form-head">
                    <h3>{activeGlossary.draft.source_term || "Новый термин"}</h3>
                    <div className="bible-form-head-right">
                      <code className="hud-mono">
                        {glossaryItems.findIndex((x) => x.key === activeGlossary.key) + 1} /{" "}
                        {glossaryItems.length}
                      </code>
                      <button
                        type="button"
                        className="icon-btn"
                        title="Удалить термин"
                        aria-label="Удалить термин"
                        onClick={() =>
                          void handleDeleteGlossary(activeGlossary.key, activeGlossary.draft)
                        }
                        data-testid="bible-delete-term-btn"
                      >
                        <IconTrash size={13} />
                      </button>
                    </div>
                  </div>

                  <div className="bible-fields-grid">
                    <label className="bible-field">
                      <span>Оригинал</span>
                      <input
                        ref={glossarySourceInputRef}
                        className={`m3-input ${
                          fieldError?.tab === "glossary" &&
                          fieldError.itemKey === activeGlossary.key &&
                          fieldError.field === "source_term"
                            ? "invalid"
                            : ""
                        }`}
                        aria-invalid={
                          fieldError?.tab === "glossary" &&
                          fieldError.itemKey === activeGlossary.key &&
                          fieldError.field === "source_term"
                        }
                        placeholder="Literature Club"
                        value={activeGlossary.draft.source_term}
                        onChange={(e) =>
                          updateGlossaryField(activeGlossary.key, activeGlossary.draft, {
                            source_term: e.target.value,
                          })
                        }
                        data-testid="bible-term-source"
                      />
                      {fieldError?.tab === "glossary" &&
                        fieldError.itemKey === activeGlossary.key &&
                        fieldError.field === "source_term" && (
                          <span
                            className="bible-field-error"
                            role="alert"
                            data-testid="bible-field-error"
                          >
                            {fieldError.message}
                          </span>
                        )}
                    </label>
                    <label className="bible-field">
                      <span>Перевод</span>
                      <input
                        ref={glossaryTargetInputRef}
                        className={`m3-input ${
                          fieldError?.tab === "glossary" &&
                          fieldError.itemKey === activeGlossary.key &&
                          fieldError.field === "target_term"
                            ? "invalid"
                            : ""
                        }`}
                        aria-invalid={
                          fieldError?.tab === "glossary" &&
                          fieldError.itemKey === activeGlossary.key &&
                          fieldError.field === "target_term"
                        }
                        placeholder="Литературный клуб"
                        value={activeGlossary.draft.target_term}
                        onChange={(e) =>
                          updateGlossaryField(activeGlossary.key, activeGlossary.draft, {
                            target_term: e.target.value,
                          })
                        }
                        data-testid="bible-term-target"
                      />
                      {fieldError?.tab === "glossary" &&
                        fieldError.itemKey === activeGlossary.key &&
                        fieldError.field === "target_term" && (
                          <span
                            className="bible-field-error"
                            role="alert"
                            data-testid="bible-field-error"
                          >
                            {fieldError.message}
                          </span>
                        )}
                    </label>
                    <label className="bible-field full">
                      <span>Запрещённые варианты (через запятую)</span>
                      <textarea
                        className="m3-textarea"
                        rows={2}
                        placeholder="Нежелательные кальки, которые QA будет подсвечивать…"
                        value={activeGlossary.draft.forbiddenText}
                        onChange={(e) =>
                          updateGlossaryField(activeGlossary.key, activeGlossary.draft, {
                            forbiddenText: e.target.value,
                          })
                        }
                        data-testid="bible-term-forbidden"
                      />
                    </label>
                    <label className="bible-check-field full">
                      <input
                        type="checkbox"
                        checked={activeGlossary.draft.case_sensitive}
                        onChange={(e) =>
                          updateGlossaryField(activeGlossary.key, activeGlossary.draft, {
                            case_sensitive: e.target.checked,
                          })
                        }
                        data-testid="bible-term-case"
                      />
                      <span>Учитывать регистр при проверке QA</span>
                    </label>
                    <label className="bible-field full">
                      <span>Заметки</span>
                      <textarea
                        className="m3-textarea"
                        rows={2}
                        placeholder="Контекст употребления термина…"
                        value={activeGlossary.draft.notes}
                        onChange={(e) =>
                          updateGlossaryField(activeGlossary.key, activeGlossary.draft, {
                            notes: e.target.value,
                          })
                        }
                      />
                    </label>
                  </div>
                </>
              )}
            </div>
          </>
        )}

        {tab === "rules" && (
          <div className="bible-form-pane bible-rules-pane">
            <h3>Правила перевода</h3>
            <p className="hud-muted" style={{ margin: "4px 0 12px" }}>
              Общие указания для агента и всех сцен проекта (Markdown). При сохранении создаётся
              чекпоинт отката.
            </p>
            <label className="bible-field full">
              <span>Текст правил</span>
              <textarea
                className="m3-textarea bible-rules-textarea"
                rows={12}
                placeholder="Использовать «ёлочки» и длинное тире, букву «ё», сохранять имена переменных Ren'Py и авторские паузы…"
                value={effectiveRules}
                onChange={(e) => {
                  draftVersionRef.current += 1;
                  setRulesDraft(e.target.value);
                }}
                data-testid="bible-rules-textarea"
              />
            </label>
          </div>
        )}
      </div>

      {/* Footer */}
      <div className="studio-dlg-foot">
        <span className="hud-muted" style={{ fontSize: 11.5 }}>
          {isDirty
            ? "Есть несохранённые изменения (при сохранении создаётся чекпоинт)"
            : "Все изменения сохранены"}
        </span>
        <div style={{ marginLeft: "auto", display: "flex", gap: 8 }}>
          {onRequestClose && (
            <button
              type="button"
              className="m3-btn ghost sm"
              onClick={() => void guardedClose()}
              data-testid="bible-cancel-btn"
            >
              {isDirty ? "Отмена" : "Закрыть"}
            </button>
          )}
          <button
            type="button"
            className="m3-btn primary sm"
            disabled={!isDirty || saving}
            onClick={() => void handleSaveAll()}
            data-testid="bible-save-btn"
          >
            <IconCheck size={12} /> {saving ? "Сохраняю…" : "Сохранить"}
          </button>
        </div>
      </div>
    </div>
  );
}

export function BibleDrawer() {
  const open = useRetrStore((s) => s.bibleDrawerOpen);
  if (!open) return null;
  return <BibleDrawerInner />;
}

function BibleDrawerInner() {
  const project = useRetrStore((s) => s.project);
  const setOpen = useRetrStore((s) => s.setBibleDrawerOpen);
  const dialogRef = useRef<HTMLDivElement>(null);
  const projectKey = makeProjectKey(project) ?? "none";

  const requestClose = useCallback(() => {
    window.dispatchEvent(new CustomEvent("retr:bible-request-close"));
  }, []);

  useDialogKeys(dialogRef, requestClose);

  return (
    <div
      className="modal-backdrop"
      data-testid="bible-modal"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) requestClose();
      }}
    >
      <div
        ref={dialogRef}
        className="studio-dialog bible-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="Библия перевода"
      >
        <BibleEditor key={projectKey} onRequestClose={() => setOpen(false)} />
      </div>
    </div>
  );
}
