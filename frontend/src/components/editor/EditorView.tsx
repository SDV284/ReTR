import { useVirtualizer, type Virtualizer } from "@tanstack/react-virtual";
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type Msg, msg, plural, t } from "../../i18n";
import type { EntryRow as Entry, LineProgress } from "../../api/types";
import { useSlidingMark } from "../../motion/motion";
import { useListMotion } from "../../motion/useListMotion";
import {
  type EntriesScopeSnapshot,
  type FilterPreset,
  makeProjectKey,
  sameEntriesScope,
  useRetrStore,
} from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { useUiStore } from "../../store/ui";
import { speakerLabel, speakerOriginal } from "../../utils/speaker";
import { IconArrowRight, IconChevronDown, IconClose, IconSearch } from "../common/Icons";
import { ActionMenu, ErrorStrip, Rolling } from "../common/parts";
import { approveEntry, keepAsDraft } from "./entryActions";
import { EntryRow } from "./EntryRow";
import { gapMarks, gapsAreRare, isGap, nextGap } from "./gaps";
import { LabelRuler } from "./LabelRuler";

/** Сервер отдаёт не больше стольких совпадений поиска. */
const SEARCH_LIMIT = 300;

/** Что именно сейчас в списке. Пока `ready` ложно, массовые действия выключены. */
function useScope() {
  const project = useRetrStore((s) => s.project);
  const loadedScope = useRetrStore((s) => s.loadedEntriesScope);
  const loading = useRetrStore((s) => s.entriesLoading);
  const error = useRetrStore((s) => s.entriesError);
  const fileId = useRetrStore((s) => s.selectedFileId);
  const sceneLabel = useRetrStore((s) => s.selectedSceneLabel);
  const filterPreset = useRetrStore((s) => s.filterPreset);
  const query = useRetrStore((s) => s.searchQuery.trim());
  const projectKey = makeProjectKey(project);
  const synced =
    projectKey !== null &&
    sameEntriesScope(loadedScope, {
      projectKey,
      fileId,
      sceneLabel,
      filterPreset,
      searchQuery: query,
    });
  const file = project?.files.find((f) => f.id === fileId) ?? null;
  return { loadedScope, synced, ready: synced && !loading && !error, error, query, file };
}

export function EditorView() {
  const entries = useRetrStore((s) => s.entries);
  const selectedEntryId = useRetrStore((s) => s.selectedEntryId);
  const scope = useScope();
  const { file, query } = scope;
  const at = entries.findIndex((e) => e.id === selectedEntryId);

  return (
    <main className="editor" data-testid="workbench-view">
      <header className="editor-head">
        <h1 title={file?.rel_tl_path} data-testid="editor-scope">
          {query ? t("Поиск по проекту") : (file?.rel_tl_path ?? t("Весь проект"))}
        </h1>
        {query && scope.synced && (
          <small>
            {entries.length >= SEARCH_LIMIT
              ? t("первые {limit}", { limit: SEARCH_LIMIT })
              : t("найдено {entries}", { entries: entries.length })}
          </small>
        )}
        <SearchField />
      </header>
      {file && !query && <LabelRuler fileId={file.id} />}
      <ExternalChanges />
      <SkippedOnExport />
      <Filters />
      <EntryList scope={scope} />
      {scope.synced && <BulkBar ready={scope.ready} />}
      <footer className="editor-foot" data-testid="wb-status-bar">
        <span>{at >= 0 ? position(entries[at], at, entries.length) : ""}</span>
        <span>{t("Ctrl+Enter в черновик")}</span>
        <span>{t("Ctrl+Shift+Enter утвердить")}</span>
      </footer>
    </main>
  );
}

function position(entry: Entry, at: number, total: number): string {
  const c = entry.context;
  const source = c?.source_file ? `, ${c.source_file}${c.line ? `:${c.line}` : ""}` : "";
  return t("Реплика {at} из {total}{source}", { at: at + 1, total, source });
}

function SearchField() {
  const query = useRetrStore((s) => s.searchQuery);
  const setQuery = useRetrStore((s) => s.setSearchQuery);
  const [text, setText] = useState(query);

  useEffect(() => setText(query), [query]);
  useEffect(() => {
    if (text === query) return;
    const id = window.setTimeout(() => void setQuery(text), 180);
    return () => window.clearTimeout(id);
  }, [text, query, setQuery]);

  return (
    <label className="search-field">
      <IconSearch size={15} />
      <input
        type="text"
        aria-label={t("Найти в проекте")}
        placeholder={t("Найти в проекте")}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape" && text) {
            e.stopPropagation();
            void setQuery("");
          }
        }}
        data-testid="wb-search-input"
      />
      {text && (
        <button type="button" aria-label={t("Сбросить поиск")} onClick={() => void setQuery("")}>
          <IconClose size={12} />
        </button>
      )}
    </label>
  );
}

const STATE_FILTERS: ReadonlyArray<{
  id: FilterPreset;
  label: Msg;
  mark: string;
  count: (p: LineProgress) => number;
}> = [
  { id: "staged", label: msg("Ждут"), mark: "is-staged", count: (p) => p.staged },
  { id: "untranslated", label: msg("Пустые"), mark: "", count: (p) => p.untranslated },
  { id: "draft", label: msg("Черновики"), mark: "is-draft", count: (p) => p.draft },
  { id: "approved", label: msg("Готово"), mark: "is-approved", count: (p) => p.approved },
];

const MORE_FILTERS: ReadonlyArray<{ id: FilterPreset; label: Msg }> = [
  { id: "qa", label: msg("Замечания") },
  { id: "conflicts", label: msg("Конфликты") },
  { id: "bookmarked", label: msg("Закладки") },
];

/** Счётчики открытой метки, файла или всего проекта. */
function useScopeProgress(): LineProgress | undefined {
  return useRetrStore((s) => {
    const { selectedFileId: file, selectedSceneLabel: label } = s;
    if (file === null) return s.project?.overview.progress;
    if (label !== undefined) {
      const scene = s.scenes.find((x) => x.file_id === file && x.scene_label === label);
      if (scene) return scene.progress;
    }
    return s.project?.files.find((f) => f.id === file)?.progress;
  });
}

function NextGap() {
  const gap = useRetrStore((s) =>
    s.filterPreset === "untranslated" ? undefined : nextGap(s.entries, s.selectedEntryId)?.id,
  );
  const selectEntry = useRetrStore((s) => s.selectEntry);
  if (gap === undefined) return null;
  return (
    <button
      type="button"
      className="next-gap"
      title={t("К следующей пустой")}
      aria-label={t("К следующей пустой")}
      onClick={() => void selectEntry(gap)}
    >
      <IconArrowRight size={14} />
    </button>
  );
}

function Filters() {
  const preset = useRetrStore((s) => s.filterPreset);
  const searching = useRetrStore((s) => s.searchQuery.trim() !== "");
  const setPreset = useRetrStore((s) => s.setFilterPreset);
  const progress = useScopeProgress();
  const active = (id: FilterPreset) => !searching && preset === id;
  const more = MORE_FILTERS.find((f) => active(f.id));
  const root = useRef<HTMLDivElement>(null);
  useSlidingMark(root, ':scope > [aria-pressed="true"]', searching ? null : preset);

  return (
    <div ref={root} className="filters" role="group" aria-label={t("Фильтр")}>
      <button
        type="button"
        aria-pressed={active("all")}
        onClick={() => void setPreset("all")}
        data-testid="wb-filter-all"
      >
        {t("Все")}
      </button>
      {STATE_FILTERS.map((f) => (
        <Fragment key={f.id}>
          <button
            type="button"
            aria-pressed={active(f.id)}
            onClick={() => void setPreset(f.id)}
            data-testid={`wb-filter-${f.id}`}
          >
            <i className={`state-mark ${f.mark}`} />
            {t(f.label)}
            {progress && (
              <small>
                <Rolling value={f.count(progress)} />
              </small>
            )}
          </button>
          {f.id === "untranslated" && <NextGap />}
        </Fragment>
      ))}
      <ActionMenu
        label={t("Другие фильтры")}
        testId="wb-filter-more"
        trigger={
          <span className="filter-more" data-active={more ? "" : undefined}>
            {t(more?.label ?? msg("Ещё"))}
            <IconChevronDown size={12} />
          </span>
        }
        items={MORE_FILTERS.map((f) => ({
          id: f.id,
          label: t(f.label),
          run: () => void setPreset(f.id),
        }))}
      />
    </div>
  );
}

function ExternalChanges() {
  const changed = useRetrStore((s) => s.project?.external_modified);
  const files = useRetrStore((s) => s.project?.files);
  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);
  const exportTl = useRetrStore((s) => s.exportTl);
  const [hiddenFor, setHiddenFor] = useState<string | null>(null);
  if (!changed || changed.length === 0) return null;
  const key = changed.join("\n");
  if (hiddenFor === key) return null;
  // Перезапись нужна, только если в тех же файлах есть незаписанные правки.
  const conflict = files?.some((f) => f.dirty_export && changed.includes(f.rel_tl_path));
  const more = changed.length > 2 ? t(" и ещё {changed}", { changed: changed.length - 2 }) : "";

  return (
    <div className="editor-strip" data-testid="external-modified-banner">
      <ErrorStrip
        title={
          changed.length === 1 ? t("Файл изменился не в ReTR") : t("Файлы изменились не в ReTR")
        }
        detail={`${changed.slice(0, 2).join(", ")}${more}`}
        onClose={() => setHiddenFor(key)}
      >
        {conflict && (
          <button
            type="button"
            className="btn is-quiet"
            title={t("Записать ваши правки поверх изменений в файлах")}
            onClick={() => void exportTl(true)}
            data-testid="external-overwrite-btn"
          >
            {t("Записать поверх")}
          </button>
        )}
        <button
          type="button"
          className="btn"
          title={t("Файлы с вашими незаписанными правками останутся как есть")}
          onClick={() => void refreshFromGame()}
          data-testid="external-refresh-btn"
        >
          {t("Обновить из игры")}
        </button>
      </ErrorStrip>
    </div>
  );
}

function SkippedOnExport() {
  const skipped = useRetrStore((s) => s.lastExportSkipped);
  const clear = useRetrStore((s) => s.clearLastExportSkipped);
  const jump = useRetrStore((s) => s.jumpToEntry);
  const [open, setOpen] = useState(false);
  if (skipped.length === 0) return null;

  return (
    <div className="editor-strip" data-testid="export-skipped-banner">
      <ErrorStrip
        title={t("Не записалось: {count}", {
          count: plural(skipped.length, "реплика|реплики|реплик"),
        })}
        detail={t("Остальное уже в игре")}
        onClose={clear}
      >
        <button
          type="button"
          className="btn"
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          {open ? t("Свернуть") : t("Показать")}
        </button>
      </ErrorStrip>
      {open && (
        <div className="skipped-list">
          {skipped.map((s) => (
            <button
              key={s.entry_id}
              type="button"
              onClick={() => void jump(s.file_id, s.entry_id, "all")}
            >
              <span>
                {s.rel_tl_path}
                {t(", реплика")} {s.order_index + 1}
              </span>
              <small>
                {s.reason === "ambiguous"
                  ? t("в файле несколько таких строк")
                  : t("нет такой строки в файле")}
              </small>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

/** Вид списка из раздела «Интерфейс». Обычный: ось посередине, оригинал прижат к ней. */
function useLayoutClass(): string {
  return useSettingsStore(({ settings }) => {
    if (settings?.editor_original !== "left") return "";
    return settings.editor_axis === "middle" ? "is-left-text" : "is-axis-left";
  });
}

function EntryList({ scope }: { scope: ReturnType<typeof useScope> }) {
  const entries = useRetrStore((s) => s.entries);
  const characters = useRetrStore((s) => s.bible?.characters);
  const selectedId = useRetrStore((s) => s.selectedEntryId);
  const selectEntry = useRetrStore((s) => s.selectEntry);
  const commitDraft = useRetrStore((s) => s.commitDraft);
  const clearDraft = useRetrStore((s) => s.clearDraft);
  const reloadEntries = useRetrStore((s) => s.reloadEntries);
  const resetFilters = useRetrStore((s) => s.resetWorkbenchFilters);
  const narrowed = useRetrStore((s) => s.filterPreset !== "all" || s.searchQuery.trim() !== "");
  // В отборе «Пустые» пропуском была бы каждая строка.
  const onlyEmpty = useRetrStore((s) => s.filterPreset === "untranslated");
  const layout = useLayoutClass();
  const rare = gapsAreRare(useScopeProgress()) && !onlyEmpty;

  const listRef = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => listRef.current,
    getItemKey: (i) => entries[i].id,
    estimateSize: (i) => (entries[i].id === selectedId ? 150 : 40),
    overscan: 12,
  });

  const s = scope.loadedScope;
  useListMotion(
    listRef,
    virtualizer,
    entries,
    selectedId,
    s
      ? [s.projectKey, s.fileId, String(s.sceneLabel), s.filterPreset, s.searchQuery].join("\n")
      : "",
  );
  useSelection(scope.synced ? scope.loadedScope : null, virtualizer);

  // Ушли с реплики: набранный текст сохраняется, даже если поле уже исчезло.
  const prevId = useRef<number | null>(null);
  useEffect(() => {
    const prev = prevId.current;
    prevId.current = selectedId;
    if (
      prev !== null &&
      prev !== selectedId &&
      useRetrStore.getState().drafts[prev] !== undefined
    ) {
      void commitDraft(prev);
    }
  }, [selectedId, commitDraft]);

  const field = () => listRef.current?.querySelector<HTMLTextAreaElement>(".is-selected textarea");

  const onKeyDown = (e: React.KeyboardEvent) => {
    const entry = entries.find((x) => x.id === selectedId);
    const target = e.target as HTMLElement;
    const typing = target.tagName === "TEXTAREA";
    const onList = target === listRef.current;
    if (!entry || !(typing || onList)) return;
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      listRef.current?.focus({ preventScroll: true });
      void (e.shiftKey ? approveEntry(entry) : keepAsDraft(entry));
    } else if (e.key === "Escape" && typing) {
      e.preventDefault();
      clearDraft(entry.id);
      listRef.current?.focus({ preventScroll: true });
    } else if (e.key === "Enter" && onList) {
      const el = field();
      if (el) {
        e.preventDefault();
        el.focus();
      }
    } else if (onList && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      const next = entries[entries.indexOf(entry) + (e.key === "ArrowDown" ? 1 : -1)];
      if (next) void selectEntry(next.id);
    }
  };

  const onClick = (e: React.MouseEvent) => {
    const target = e.target as HTMLElement;
    const row = target.closest<HTMLElement>("[data-entry-id]");
    const id = Number(row?.dataset.entryId);
    if (!row || !id || id === selectedId) return;
    const toText = target.closest(".line-text") !== null;
    void selectEntry(id);
    // Нажали на перевод: сразу ставим курсор в поле.
    if (toText) requestAnimationFrame(() => field()?.focus({ preventScroll: true }));
  };

  if (scope.error) {
    return (
      <div className="editor-list is-empty" data-testid="wb-error-state">
        <p>
          {t("Не удалось прочитать реплики.")} {scope.error}
        </p>
        <button type="button" className="btn" onClick={() => void reloadEntries()}>
          {t("Повторить")}
        </button>
      </div>
    );
  }
  if (!scope.synced) {
    return (
      <div className="editor-list is-empty" data-testid="wb-loading-state">
        <p className="work-note">
          <i className="state-mark is-running" />

          {t("Читаю реплики")}
        </p>
      </div>
    );
  }
  if (entries.length === 0) {
    return (
      <div className="editor-list is-empty">
        <p>
          {scope.query
            ? t("Ничего не нашлось.")
            : narrowed
              ? t("Здесь всё разобрано.")
              : t("Реплик нет.")}
        </p>
        {narrowed && (
          <button type="button" className="btn" onClick={() => void resetFilters()}>
            {t("Показать весь проект")}
          </button>
        )}
      </div>
    );
  }

  return (
    <div className={`list-wrap ${layout} ${rare ? "is-rare" : ""}`}>
      <div
        ref={listRef}
        className="editor-list"
        tabIndex={0}
        role="region"
        aria-label={t("Реплики")}
        onKeyDown={onKeyDown}
        onClick={onClick}
      >
        <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
          {virtualizer.getVirtualItems().map((item) => {
            const entry = entries[item.index];
            const prev: Entry | undefined = entries[item.index - 1];
            const next: Entry | undefined = entries[item.index + 1];
            const near = [
              prev?.id === selectedId && "after-selected",
              rare && isGap(prev) && "after-gap",
              rare && isGap(next) && !newDirections(entry, next) && "before-gap",
            ].filter(Boolean);
            return (
              <div
                key={item.key}
                data-index={item.index}
                ref={virtualizer.measureElement}
                className={["editor-item", ...near].join(" ")}
                style={{ transform: `translateY(${item.start}px)` }}
              >
                <EntryRow
                  entry={entry}
                  speaker={entry.speaker_tag ? speakerLabel(entry, characters) : ""}
                  speakerOriginal={speakerOriginal(entry.speaker_tag, characters)}
                  directions={newDirections(prev, entry)}
                  selected={entry.id === selectedId}
                />
              </div>
            );
          })}
        </div>
      </div>
      {rare && <GapRail entries={entries} virtualizer={virtualizer} />}
    </div>
  );
}

/** Где в списке пропуски: отметки рядом с полосой прокрутки. С клавиатуры к ним ведёт `NextGap`. */
function GapRail({
  entries,
  virtualizer,
}: {
  entries: Entry[];
  virtualizer: Virtualizer<HTMLDivElement, Element>;
}) {
  const selectEntry = useRetrStore((s) => s.selectEntry);
  const gaps = useMemo(() => entries.flatMap((e, i) => (isGap(e) ? [i] : [])), [entries]);
  const marks = gapMarks(
    gaps,
    (i) => virtualizer.measurementsCache[i],
    virtualizer.getTotalSize(),
    virtualizer.scrollRect?.height ?? 0,
  );
  return (
    <div className="gap-rail">
      {marks.map((m) => (
        <button
          key={m.index}
          type="button"
          tabIndex={-1}
          title={m.count === 1 ? t("Нет перевода") : t("Нет перевода: {count}", { count: m.count })}
          aria-label={t("Нет перевода, реплика {index}", { index: m.index + 1 })}
          style={{ top: m.top, height: m.height + 8 }}
          onClick={() => void selectEntry(entries[m.index].id)}
        />
      ))}
    </div>
  );
}

const NO_DIRECTIONS: string[] = [];

/** Ремарки показываем только там, где сцена изменилась. */
function newDirections(prev: Entry | undefined, entry: Entry): string[] | null {
  const now = entry.context?.stage_directions ?? NO_DIRECTIONS;
  if (now.length === 0) return null;
  const before = prev?.context?.stage_directions ?? NO_DIRECTIONS;
  return now.join("|") === before.join("|") ? null : now;
}

/** В списке всегда есть выбранная реплика, и она видна. */
function useSelection(
  scope: EntriesScopeSnapshot | null,
  virtualizer: Virtualizer<HTMLDivElement, Element>,
) {
  const entries = useRetrStore((s) => s.entries);
  const selectedId = useRetrStore((s) => s.selectedEntryId);
  const selectEntry = useRetrStore((s) => s.selectEntry);
  const last = useRef<{ id: number | null; index: number; scope: EntriesScopeSnapshot | null }>({
    id: null,
    index: 0,
    scope: null,
  });

  // До показа кадра: иначе список на миг виден на старом месте.
  useLayoutEffect(() => {
    if (!scope || entries.length === 0) return;
    const sameScope = sameEntriesScope(last.current.scope, scope);
    const index = entries.findIndex((e) => e.id === selectedId);
    if (index < 0) {
      // Решённая реплика ушла из списка: на её месте уже следующая.
      const at = sameScope ? Math.min(last.current.index, entries.length - 1) : 0;
      void selectEntry(entries[at].id);
      return;
    }
    const moved = last.current.id !== selectedId || !sameScope;
    last.current = { id: selectedId, index, scope };
    // Фоновое обновление списка прокрутку не трогает.
    if (!moved) return;
    // Далёкую реплику ставим в середину, чтобы были видны соседние.
    const seen = virtualizer.range;
    const near = seen !== null && index >= seen.startIndex - 1 && index <= seen.endIndex + 1;
    virtualizer.scrollToIndex(index, { align: sameScope && near ? "auto" : "center" });
  }, [scope, entries, selectedId, selectEntry, virtualizer]);
}

/** Действия сразу со всеми предложениями, которые сейчас в списке. */
function BulkBar({ ready }: { ready: boolean }) {
  const entries = useRetrStore((s) => s.entries);
  const drafts = useRetrStore((s) => s.drafts);
  const busy = useRetrStore((s) => s.bulkActionBusy);
  const accept = useRetrStore((s) => s.acceptVisibleEntries);
  const rejectScope = useRetrStore((s) => s.rejectScope);
  const locked = useRef(false);

  // Те же правила, что в `accept_scope`: спорные реплики (несколько вариантов или правка
  // человека после предложения) массовое действие не трогает.
  const { waiting, clear, clean } = useMemo(() => {
    const waiting = entries.filter((e) => e.pending_staged.length > 0);
    const clear = waiting.filter(
      (e) =>
        e.pending_staged.length === 1 &&
        !e.pending_staged[0].is_stale &&
        (drafts[e.id] === undefined || drafts[e.id] === e.current_text),
    );
    const clean = clear.filter((e) => {
      const c = e.pending_staged[0];
      return c.qa_issues.length === 0 && (c.qa_status ?? "ok") === "ok";
    });
    return { waiting, clear, clean };
  }, [entries, drafts]);

  if (waiting.length === 0) return null;
  const off = !ready || busy;

  const once = async (action: () => Promise<unknown>) => {
    if (off || locked.current) return;
    locked.current = true;
    try {
      await action();
    } finally {
      locked.current = false;
    }
  };

  const rejectAll = () =>
    once(async () => {
      const ids = waiting.flatMap((e) => e.pending_staged.map((c) => c.id));
      const choice = await useUiStore.getState().confirm({
        title: t("Отклонить предложения?"),
        message: t("Нынешние переводы останутся как есть. Вернуть предложения нельзя."),
        details: [[t("Предложений"), String(ids.length)]],
        buttons: [
          { id: "reject", label: t("Отклонить"), variant: "danger" },
          { id: "cancel", label: t("Отмена") },
        ],
      });
      if (choice === "reject") await rejectScope({ kind: "staged_ids", staged_ids: ids });
    });

  return (
    <section className="bulk-bar" aria-label={t("Все предложения")} data-testid="wb-bulk-bar">
      <span data-testid="wb-bulk-scope">
        {plural(waiting.length, "ждёт решения|ждут решения|ждут решения")}
        {waiting.length > clear.length && (
          <small>
            {t("конфликтов:")} {waiting.length - clear.length}
          </small>
        )}
      </span>
      <ActionMenu
        label={t("Ещё действия с предложениями")}
        testId="wb-bulk-menu"
        items={[
          {
            id: "reject",
            label: t("Отклонить все"),
            danger: true,
            disabled: off,
            run: () => void rejectAll(),
          },
        ]}
      />
      {clean.length < clear.length && (
        <button
          type="button"
          className="btn is-quiet"
          disabled={off || clean.length === 0}
          onClick={() => void once(() => accept(waiting, true))}
          data-testid="wb-accept-clean-btn"
        >
          {t("Только без замечаний,")} {clean.length}
        </button>
      )}
      <button
        type="button"
        className="btn"
        title={t("В черновики")}
        disabled={off || clear.length === 0}
        onClick={() => void once(() => accept(waiting, false))}
        data-testid="wb-accept-all-btn"
      >
        {t("Принять все,")} {clear.length}
      </button>
    </section>
  );
}
