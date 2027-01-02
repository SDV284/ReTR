import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { t } from "../../i18n";
import type { BibleSaveBatch } from "../../api/types";
import { setBibleGuard, useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import {
  type BibleTab,
  type CharDraft,
  type FieldError,
  type GlossaryDraft,
  charDraftsEqual,
  charTitle,
  charToDraft,
  glossaryDraftsEqual,
  glossaryToDraft,
  isCharModified,
  isGlossaryModified,
  newEmptyCharDraft,
  newEmptyGlossaryDraft,
  pairsToMap,
} from "./bibleDrafts";

let newDraftSeq = 0;

/** Черновики Библии: правки копятся по карточкам и записываются одним сохранением. */
export function useBibleDrafts() {
  const bible = useRetrStore((s) => s.bible);
  const bibleInitialSpeaker = useRetrStore((s) => s.bibleInitialSpeaker);
  const loadBible = useRetrStore((s) => s.loadBible);
  const deleteCharacter = useRetrStore((s) => s.deleteCharacter);
  const deleteGlossaryTerm = useRetrStore((s) => s.deleteGlossaryTerm);
  const saveBibleBatch = useRetrStore((s) => s.saveBibleBatch);
  const buildBibleWithAgent = useRetrStore((s) => s.buildBibleWithAgent);
  const setBibleDirty = useRetrStore((s) => s.setBibleDirty);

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
    const key = `__new_char_${++newDraftSeq}`;
    setFieldError(null);
    setCharDrafts((prev) => ({ ...prev, [key]: newEmptyCharDraft(key) }));
    setSelectedCharKey(key);
    setTab("characters");
    setSearch("");
  };

  const handleAddGlossary = () => {
    draftVersionRef.current += 1;
    const key = `__new_term_${++newDraftSeq}`;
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
      title: t("Удалить «{charTitle}»?", { charTitle: charTitle(draft) }),
      message: t("Агент перестанет учитывать эту карточку. Вернуть можно в «Истории»."),
      buttons: [
        { id: "delete", label: t("Удалить"), variant: "danger" },
        { id: "cancel", label: t("Отмена") },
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
      title: t("Удалить «{target_term}»?", { target_term: draft.target_term || draft.source_term }),
      message: t("Агент перестанет учитывать этот термин. Вернуть можно в «Истории»."),
      buttons: [
        { id: "delete", label: t("Удалить"), variant: "danger" },
        { id: "cancel", label: t("Отмена") },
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

  const focusFieldAfterRender = useCallback((field: FieldError["field"]) => {
    window.setTimeout(() => {
      if (field === "tag") charTagInputRef.current?.focus();
      else if (field === "source_term") glossarySourceInputRef.current?.focus();
      else if (field === "target_term") glossaryTargetInputRef.current?.focus();
    }, 0);
  }, []);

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
          message: t("Заполните тег Ren'Py у персонажа"),
        });
      }
    }
    for (const item of dirtyGlossary) {
      if (!item.draft.source_term.trim()) {
        return failValidation({
          tab: "glossary",
          itemKey: item.key,
          field: "source_term",
          message: t("Заполните оригинал термина"),
        });
      }
      if (!item.draft.target_term.trim()) {
        return failValidation({
          tab: "glossary",
          itemKey: item.key,
          field: "target_term",
          message: t("Заполните перевод термина"),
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
          message: t("Тег «{tag}» уже занят другой карточкой персонажа", { tag }),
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
          message: t("Термин «{src}» уже существует в глоссарии", { src }),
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

  const discardAll = useCallback(() => {
    setCharDrafts({});
    setGlossaryDrafts({});
    setRulesDraft(null);
    setFieldError(null);
  }, []);

  const handleDiscard = async () => {
    if (dirtyChars.length + dirtyGlossary.length + (rulesDirty ? 1 : 0) > 1) {
      const choice = await useUiStore.getState().confirm({
        title: t("Отменить все изменения?"),
        message: t("Правки во всех карточках Библии пропадут."),
        buttons: [
          { id: "discard", label: t("Отменить изменения"), variant: "danger" },
          { id: "stay", label: t("Остаться") },
        ],
      });
      if (choice !== "discard") return;
    }
    discardAll();
  };

  /** Можно ли уходить: `true`, когда всё сохранено или пользователь решил бросить правки. */
  const confirmLeave = useCallback(async (): Promise<boolean> => {
    if (!isDirty) return true;
    const choice = await useUiStore.getState().confirm({
      title: t("Сохранить изменения в Библии?"),
      message: t("Иначе правки в карточках пропадут."),
      buttons: [
        { id: "save", label: t("Сохранить и закрыть"), variant: "primary" },
        { id: "discard", label: t("Не сохранять"), variant: "danger" },
        { id: "stay", label: t("Остаться") },
      ],
    });
    if (choice === "save") {
      const versionBeforeSave = draftVersionRef.current;
      // Правки, внесённые во время сохранения, ещё не записаны: остаёмся.
      return (await handleSaveAll()) && draftVersionRef.current === versionBeforeSave;
    }
    if (choice !== "discard") return false;
    discardAll();
    return true;
  }, [isDirty, handleSaveAll, discardAll]);

  useEffect(() => {
    setBibleGuard(confirmLeave);
    return () => setBibleGuard(null);
  }, [confirmLeave]);

  useEffect(() => {
    setBibleDirty(isDirty);
    return () => setBibleDirty(false);
  }, [isDirty, setBibleDirty]);

  const handleAutoBuild = async () => {
    if (isDirty) {
      const choice = await useUiStore.getState().confirm({
        title: t("Запустить автосборку Библии?"),
        message: t("Есть несохранённые правки. Сохранить их перед запуском агента?"),
        buttons: [
          { id: "save", label: t("Сохранить и запустить"), variant: "primary" },
          { id: "discard", label: t("Запустить без сохранения") },
          { id: "cancel", label: t("Отмена") },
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
    void buildBibleWithAgent();
  };

  return {
    bible,
    tab,
    setTab: (next: BibleTab) => {
      setTab(next);
      setSearch("");
    },
    search,
    setSearch,
    charItems,
    filteredChars,
    activeChar,
    selectChar: setSelectedCharKey,
    updateChar: updateCharField,
    addChar: handleAddChar,
    deleteChar: handleDeleteChar,
    filteredGlossary,
    activeGlossary,
    selectGlossary: setSelectedGlossaryKey,
    updateGlossary: updateGlossaryField,
    addGlossary: handleAddGlossary,
    deleteGlossary: handleDeleteGlossary,
    rules: effectiveRules,
    setRules: (text: string) => {
      draftVersionRef.current += 1;
      setRulesDraft(text);
    },
    fieldError,
    charTagInputRef,
    glossarySourceInputRef,
    glossaryTargetInputRef,
    isDirty,
    saving,
    saveAll: handleSaveAll,
    discard: handleDiscard,
    autoBuild: handleAutoBuild,
  };
}

export type BibleDrafts = ReturnType<typeof useBibleDrafts>;
