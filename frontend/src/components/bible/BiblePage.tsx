import { useEffect, useRef, useState } from "react";
import { type Msg, msg, t } from "../../i18n";
import { api } from "../../api/ipc";
import { useSlidingMark } from "../../motion/motion";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { IconCollapse, IconSearch } from "../common/Icons";
import { SwitchRow } from "../common/parts";
import { type BibleTab, charTitle } from "./bibleDrafts";
import { CharacterForm } from "./CharacterForm";
import { TermForm } from "./TermForm";
import { type BibleDrafts, useBibleDrafts } from "./useBibleDrafts";

const TABS: ReadonlyArray<{ id: BibleTab; label: Msg }> = [
  { id: "characters", label: msg("Персонажи") },
  { id: "glossary", label: msg("Глоссарий") },
  { id: "rules", label: msg("Стиль") },
];

/** Библия во весь центр: здесь её правят. В панели справа её только читают. */
export function BiblePage() {
  const project = useRetrStore((s) => s.project);
  const policy = useRetrStore((s) => s.bible?.write_policy);
  const setPolicy = useRetrStore((s) => s.setBibleWritePolicy);
  const leaveBible = useRetrStore((s) => s.leaveBible);
  const setAgentTool = useRetrStore((s) => s.setAgentTool);
  const setEditorTool = useRetrStore((s) => s.setEditorTool);
  const buildSession = useRetrStore((s) =>
    s.bibleBuildSessionId !== null && s.streamingBySession[s.bibleBuildSessionId]
      ? s.bibleBuildSessionId
      : null,
  );
  const cancelTurn = useRetrStore((s) => s.cancelAgentTurn);
  const d = useBibleDrafts();
  const page = useRef<HTMLElement>(null);
  const tabs = useRef<HTMLDivElement>(null);
  useSlidingMark(tabs, '[aria-selected="true"]', d.tab);

  const collapse = async () => {
    if (!(await leaveBible())) return;
    if (useRetrStore.getState().uiMode === "agent") setAgentTool("bible");
    else setEditorTool("bible");
  };

  // Ctrl+S здесь сохраняет Библию, а не записывает перевод в игру.
  const actions = useRef({ collapse, save: d.saveAll });
  actions.current = { collapse, save: d.saveAll };
  useEffect(() => {
    const here = () =>
      !page.current?.closest("[inert]") && !document.querySelector('[aria-modal="true"]');
    const onSave = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.code !== "KeyS" || !here()) return;
      e.preventDefault();
      e.stopPropagation();
      void actions.current.save();
    };
    const onEscape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || !here()) return;
      const inside = e.target instanceof Element && page.current?.contains(e.target);
      if (inside || e.target === document.body) void actions.current.collapse();
    };
    window.addEventListener("keydown", onSave, true);
    window.addEventListener("keydown", onEscape);
    return () => {
      window.removeEventListener("keydown", onSave, true);
      window.removeEventListener("keydown", onEscape);
    };
  }, []);

  return (
    <main ref={page} className="chat bible" aria-label={t("Библия")} data-testid="bible-editor">
      <header className="chat-head">
        <h1>{t("Библия")}</h1>
        <small>{project?.name}</small>
      </header>
      <div className="bible-bar">
        <div ref={tabs} className="tool-tabs" role="tablist" aria-label={t("Разделы Библии")}>
          {TABS.map((item) => (
            <button
              key={item.id}
              type="button"
              role="tab"
              aria-selected={d.tab === item.id}
              onClick={() => d.setTab(item.id)}
              data-testid={`bible-tab-${item.id}`}
            >
              {t(item.label)}
            </button>
          ))}
        </div>
        <SwitchRow
          title={t("Агент может дополнять")}
          checked={policy === "checkpoint"}
          onChange={(on) => void setPolicy(on ? "checkpoint" : "read_only")}
          testId="bible-page-policy"
        />
        {buildSession === null && (
          <button
            type="button"
            className="btn"
            onClick={() => void d.autoBuild()}
            title={t("Агент прочитает первые сцены и заполнит карточки")}
            data-testid="bible-autobuild-btn"
          >
            {t("Собрать с агентом")}
          </button>
        )}
        <button
          type="button"
          className="tool"
          onClick={() => void collapse()}
          title={t("Свернуть в панель")}
          aria-label={t("Свернуть Библию в панель")}
          data-testid="bible-close-btn"
        >
          <IconCollapse size={16} />
        </button>
      </div>
      {buildSession !== null && (
        <div className="bible-build" role="status">
          <i className="is-running" />
          <span>{t("Агент собирает Библию")}</span>
          <button
            type="button"
            className="btn is-quiet"
            onClick={() => void cancelTurn(buildSession)}
          >
            {t("Остановить")}
          </button>
        </div>
      )}
      {!d.bible ? (
        <div className="bible-body" />
      ) : d.tab === "rules" ? (
        <div className="bible-card">
          <h2>{t("Правила перевода")}</h2>
          <label className="field">
            {t("Агент читает их перед каждой задачей")}
            <textarea
              rows={9}
              value={d.rules}
              placeholder={t("Кавычки «ёлочки», имена склоняем, теги не трогаем")}
              onChange={(e) => d.setRules(e.target.value)}
              data-testid="bible-rules-textarea"
            />
          </label>
        </div>
      ) : (
        <div className="bible-body">
          {d.tab === "characters" ? <Characters d={d} /> : <Glossary d={d} />}
        </div>
      )}
      {d.isDirty && (
        <footer className="bible-save bracket">
          <span>{t("Есть несохранённые изменения")}</span>
          <button
            type="button"
            className="btn is-quiet"
            disabled={d.saving}
            onClick={() => void d.discard()}
            data-testid="bible-discard-btn"
          >
            {t("Отменить")}
          </button>
          <button
            type="button"
            className="btn is-primary"
            disabled={d.saving}
            onClick={() => void d.saveAll()}
            title="Ctrl+S"
            data-testid="bible-save-btn"
          >
            {d.saving ? t("Сохраняю") : t("Сохранить")}
          </button>
        </footer>
      )}
    </main>
  );
}

interface ListItem {
  key: string;
  title: string;
  original: string;
  missing?: string;
  dirty: boolean;
  count?: number;
  testId: string;
}

function CardList({
  d,
  label,
  placeholder,
  empty,
  items,
  selected,
  onSelect,
  onAdd,
  addTestId,
}: {
  d: BibleDrafts;
  label: string;
  placeholder: string;
  empty: string;
  items: ListItem[];
  selected: string | undefined;
  onSelect: (key: string) => void;
  onAdd: () => void;
  addTestId: string;
}) {
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [selected]);
  const step = (e: React.KeyboardEvent) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const at = items.findIndex((i) => i.key === selected);
    const next = items[at + (e.key === "ArrowDown" ? 1 : -1)];
    if (!next) return;
    onSelect(next.key);
    list.current?.querySelectorAll("button")[items.indexOf(next)]?.focus();
  };
  return (
    <div className="bible-list">
      <label className="search-field">
        <IconSearch size={15} />
        <input
          type="search"
          value={d.search}
          placeholder={placeholder}
          aria-label={placeholder}
          onChange={(e) => d.setSearch(e.target.value)}
          data-testid="bible-search-input"
        />
      </label>
      <div ref={list} role="listbox" aria-label={label} onKeyDown={step}>
        {items.length === 0 && (
          <p className="tool-note">{d.search.trim() ? t("Ничего не нашлось.") : empty}</p>
        )}
        {items.map((i) => (
          <button
            key={i.key}
            type="button"
            role="option"
            aria-selected={i.key === selected}
            tabIndex={i.key === selected ? 0 : -1}
            onClick={() => onSelect(i.key)}
            data-testid={i.testId}
          >
            <strong>{i.title}</strong>
            <small>
              {i.dirty && (
                <i
                  className="unsaved"
                  role="img"
                  aria-label={t("Не сохранено")}
                  title={t("Не сохранено")}
                />
              )}
              {i.count || ""}
            </small>
            {i.original && i.original !== i.title && <small>{i.original}</small>}
            {i.missing && <small className="is-accent">{i.missing}</small>}
          </button>
        ))}
      </div>
      <button type="button" className="btn" onClick={onAdd} data-testid={addTestId}>
        {t("Добавить")}
      </button>
    </div>
  );
}

function Characters({ d }: { d: BibleDrafts }) {
  const total = useRetrStore((s) => s.project?.overview.total_entries);
  const [counts, setCounts] = useState<Record<string, number>>({});
  useEffect(() => {
    let alive = true;
    void api
      .retrSpeakerCounts()
      .then((next) => alive && setCounts(next))
      .catch((e: unknown) => useUiStore.getState().pushToast("error", String(e)));
    return () => {
      alive = false;
    };
  }, [total]);
  const item = d.activeChar;
  return (
    <>
      <CardList
        d={d}
        label={t("Персонажи")}
        placeholder={t("Найти персонажа")}
        empty={t("Персонажей пока нет.")}
        items={d.filteredChars.map(({ key, draft, dirty }) => ({
          key,
          title: charTitle(draft),
          original: draft.original_name,
          missing: draft.speech_style.trim() ? undefined : t("нет описания"),
          dirty,
          count: counts[draft.isNew ? draft.tag : draft.originalTag],
          testId: `bible-char-item-${draft.tag || key}`,
        }))}
        selected={item?.key}
        onSelect={d.selectChar}
        onAdd={d.addChar}
        addTestId="bible-add-char-btn"
      />
      {item ? (
        <div className="bible-card" key={item.key}>
          <CharacterForm d={d} item={item} />
        </div>
      ) : (
        <div className="bible-card">
          <p className="tool-note">
            {t(
              "Агент переводит точнее, когда знает, кто говорит. Соберите карточки с ним или добавьте первую сами.",
            )}
          </p>
        </div>
      )}
    </>
  );
}

function Glossary({ d }: { d: BibleDrafts }) {
  const item = d.activeGlossary;
  return (
    <>
      <CardList
        d={d}
        label={t("Глоссарий")}
        placeholder={t("Найти термин")}
        empty={t("Терминов пока нет.")}
        items={d.filteredGlossary.map(({ key, draft, dirty }) => ({
          key,
          title: draft.target_term.trim() || draft.source_term.trim() || t("Новый термин"),
          original: draft.source_term,
          dirty,
          testId: `bible-term-item-${draft.source_term || key}`,
        }))}
        selected={item?.key}
        onSelect={d.selectGlossary}
        onAdd={d.addGlossary}
        addTestId="bible-add-term-btn"
      />
      {item ? (
        <div className="bible-card" key={item.key}>
          <TermForm d={d} item={item} />
        </div>
      ) : (
        <div className="bible-card">
          <p className="tool-note">
            {t(
              "Добавьте слова, которые всегда переводятся одинаково. ReTR отметит реплики, где они переведены иначе.",
            )}
          </p>
        </div>
      )}
    </>
  );
}
