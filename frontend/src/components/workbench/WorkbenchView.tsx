import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import type { StagedEditRow } from "../../api/types";
import {
  type EntriesScopeSnapshot,
  type FilterPreset,
  makeProjectKey,
  sameEntriesScope,
  useRetrStore,
} from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { IconCheck, IconClose, IconPanelRight, IconSearch } from "../common/Icons";
import { EntryRowItem } from "./EntryRowItem";
import { WorkbenchRightPanel } from "./WorkbenchRightPanel";
import { WorkbenchSidebar } from "./WorkbenchSidebar";

const FILTER_LABELS: Record<FilterPreset, string> = {
  all: "Все",
  untranslated: "Пустые",
  draft: "Черновики",
  approved: "Вычитано",
  staged: "Предложения",
  conflicts: "Конфликты",
  qa: "QA",
  bookmarked: "Закладки",
};

function isStagedQaOk(c: StagedEditRow): boolean {
  if (c.qa_status !== undefined) {
    return c.qa_status === "ok" && c.qa_issues.length === 0;
  }
  return c.qa_issues.length === 0;
}

function formatScopeLabel(
  scope: EntriesScopeSnapshot,
  files: ReadonlyArray<{ id: number; rel_tl_path: string }>,
  rowCount: number | null,
): string {
  if (scope.searchQuery !== "") {
    return `Поиск «${scope.searchQuery}»${rowCount !== null && rowCount >= 300 ? " (первые 300)" : ""}`;
  }
  const activeFileName =
    scope.fileId !== null
      ? (files.find((f) => f.id === scope.fileId)?.rel_tl_path ?? `#${scope.fileId}`)
      : null;
  const base =
    scope.fileId !== null && scope.sceneLabel !== undefined
      ? `${activeFileName ?? "файл"} / ${scope.sceneLabel ?? "(без метки)"}`
      : scope.fileId !== null
        ? (activeFileName ?? "файл")
        : "Весь проект";
  if (scope.filterPreset !== "all" && scope.filterPreset !== "staged") {
    return `${base} · фильтр «${FILTER_LABELS[scope.filterPreset]}»`;
  }
  return base;
}

export function WorkbenchView() {
  const project = useRetrStore((s) => s.project);
  const entries = useRetrStore((s) => s.entries);
  const loadedEntriesScope = useRetrStore((s) => s.loadedEntriesScope);
  const entriesLoading = useRetrStore((s) => s.entriesLoading);
  const entriesError = useRetrStore((s) => s.entriesError);
  const bulkActionBusy = useRetrStore((s) => s.bulkActionBusy);
  const drafts = useRetrStore((s) => s.drafts);
  const lastExportSkipped = useRetrStore((s) => s.lastExportSkipped);
  const selectedFileId = useRetrStore((s) => s.selectedFileId);
  const selectedSceneLabel = useRetrStore((s) => s.selectedSceneLabel);
  const filterPreset = useRetrStore((s) => s.filterPreset);
  const searchQuery = useRetrStore((s) => s.searchQuery);
  const selectedEntryId = useRetrStore((s) => s.selectedEntryId);
  const inspectorOpen = useRetrStore((s) => s.inspectorOpen);

  const setFilterPreset = useRetrStore((s) => s.setFilterPreset);
  const setSearchQuery = useRetrStore((s) => s.setSearchQuery);
  const resetWorkbenchFilters = useRetrStore((s) => s.resetWorkbenchFilters);
  const reloadEntries = useRetrStore((s) => s.reloadEntries);
  const setInspectorOpen = useRetrStore((s) => s.setInspectorOpen);
  const rejectScope = useRetrStore((s) => s.rejectScope);
  const acceptVisibleEntries = useRetrStore((s) => s.acceptVisibleEntries);
  const exportTl = useRetrStore((s) => s.exportTl);
  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);
  const jumpToEntry = useRetrStore((s) => s.jumpToEntry);
  const clearLastExportSkipped = useRetrStore((s) => s.clearLastExportSkipped);

  const [localSearch, setLocalSearch] = useState(searchQuery);
  const parentRef = useRef<HTMLDivElement>(null);
  const bulkLockRef = useRef(false);
  const lastScrolledRef = useRef<{
    entryId: number | null;
    scope: EntriesScopeSnapshot | null;
  }>({ entryId: null, scope: null });

  useEffect(() => {
    setLocalSearch(searchQuery);
  }, [searchQuery]);

  // Debounced FTS5 search
  useEffect(() => {
    const id = window.setTimeout(() => {
      if (localSearch !== searchQuery) {
        void setSearchQuery(localSearch);
      }
    }, 180);
    return () => window.clearTimeout(id);
  }, [localSearch, searchQuery, setSearchQuery]);

  const virtualizer = useVirtualizer({
    count: entries.length,
    getScrollElement: () => parentRef.current,
    estimateSize: (index) => {
      const row = entries[index];
      return row && row.pending_staged.length > 0 ? 162 : 96;
    },
    overscan: 10,
  });

  // Scroll to selected entry only when selection or loaded scope changes,
  // not on background entries reloads (preserves user scroll & active editing during batch/save).
  useEffect(() => {
    if (selectedEntryId === null) {
      lastScrolledRef.current = { entryId: null, scope: loadedEntriesScope };
      return;
    }
    const prev = lastScrolledRef.current;
    const sameSelection = prev.entryId === selectedEntryId;
    const sameScope = Boolean(
      prev.scope && loadedEntriesScope && sameEntriesScope(prev.scope, loadedEntriesScope),
    );
    if (sameSelection && sameScope) return;
    const idx = entries.findIndex((e) => e.id === selectedEntryId);
    if (idx >= 0) {
      lastScrolledRef.current = { entryId: selectedEntryId, scope: loadedEntriesScope };
      virtualizer.scrollToIndex(idx, { align: "center" });
    }
  }, [selectedEntryId, entries, loadedEntriesScope, virtualizer]);

  const selectedEntry = useMemo(
    () => entries.find((e) => e.id === selectedEntryId) ?? null,
    [entries, selectedEntryId],
  );

  const projectKey = useMemo(() => makeProjectKey(project), [project]);

  const requestedScope: EntriesScopeSnapshot | null = useMemo(() => {
    if (!projectKey) return null;
    return {
      projectKey,
      fileId: selectedFileId,
      sceneLabel: selectedSceneLabel,
      filterPreset,
      searchQuery: searchQuery.trim(),
    };
  }, [projectKey, selectedFileId, selectedSceneLabel, filterPreset, searchQuery]);

  const isSearchActive = searchQuery.trim() !== "";
  const isSearchPending = localSearch.trim() !== searchQuery.trim();
  const isScopeSynced = Boolean(
    requestedScope && loadedEntriesScope && sameEntriesScope(loadedEntriesScope, requestedScope),
  );
  const isScopeReady = isScopeSynced && !entriesLoading && !entriesError && !isSearchPending;

  // Строки, счётчики и массовые действия всегда относятся строго к одной загруженной и актуальной выборке.
  const stagedEntriesInView = useMemo(
    () => (isScopeSynced ? entries.filter((e) => e.pending_staged.length > 0) : []),
    [isScopeSynced, entries],
  );

  // Точное соответствие правилам Rust `accept_scope`:
  // - пропускает конкурирующие кандидаты (>1 pending) в обоих режимах;
  // - пропускает конфликты (stale / незафиксированный ручной черновик) в обоих режимах;
  // - для «Чистые» дополнительно требует QA OK (без ошибок и предупреждений).
  const acceptableAllEntries = useMemo(
    () =>
      stagedEntriesInView.filter((e) => {
        if (e.pending_staged.length !== 1) return false;
        const c = e.pending_staged[0];
        const hasManualDraft = e.id in drafts && drafts[e.id] !== e.current_text;
        return !c.is_stale && !hasManualDraft;
      }),
    [stagedEntriesInView, drafts],
  );

  const cleanEntriesInViewCount = useMemo(
    () => acceptableAllEntries.filter((e) => isStagedQaOk(e.pending_staged[0])).length,
    [acceptableAllEntries],
  );

  const acceptableAllCount = acceptableAllEntries.length;

  const proposalsInViewCount = useMemo(
    () => stagedEntriesInView.reduce((acc, e) => acc + e.pending_staged.length, 0),
    [stagedEntriesInView],
  );

  const filesList = useMemo(() => project?.files ?? [], [project?.files]);
  const requestedScopeLabel = useMemo(
    () => (requestedScope ? formatScopeLabel(requestedScope, filesList, null) : "Весь проект"),
    [requestedScope, filesList],
  );
  const loadedScopeLabel = useMemo(
    () =>
      loadedEntriesScope
        ? formatScopeLabel(loadedEntriesScope, filesList, entries.length)
        : requestedScopeLabel,
    [loadedEntriesScope, filesList, entries.length, requestedScopeLabel],
  );

  // Перезапись нужна, только если вместе с внешними изменениями есть и незаписанные правки.
  const hasExternalConflict = filesList.some(
    (f) => f.dirty_export && project?.external_modified.includes(f.rel_tl_path),
  );

  if (!project) {
    return (
      <div className="wb-wrap">
        <section className="wb-editor" style={{ justifyContent: "center", alignItems: "center" }}>
          <div className="hud-muted">Откройте проект Ren&apos;Py, чтобы работать в Workbench.</div>
        </section>
      </div>
    );
  }

  const ov = project.overview;
  const qaTotal = ov.qa_error_count + ov.qa_warning_count;

  const filterChips: ReadonlyArray<{ id: FilterPreset; label: string }> = [
    { id: "all", label: "Все" },
    { id: "staged", label: `Предложения ${ov.pending_staged_count}` },
    { id: "qa", label: `QA ${qaTotal}` },
    { id: "untranslated", label: `Пустые ${ov.untranslated_count}` },
    { id: "draft", label: `Черновики ${ov.draft_count}` },
    { id: "approved", label: `Вычитано ${ov.approved_count}` },
    ...(ov.conflict_staged_count > 0
      ? [{ id: "conflicts" as const, label: `Конфликты ${ov.conflict_staged_count}` }]
      : []),
    { id: "bookmarked", label: "Закладки" },
  ];

  const handleBulkAccept = async (cleanOnly: boolean) => {
    if (!isScopeReady || bulkActionBusy || bulkLockRef.current) return;
    const eligibleCount = cleanOnly ? cleanEntriesInViewCount : acceptableAllCount;
    if (eligibleCount === 0) return;
    const snapshotRows = stagedEntriesInView;
    bulkLockRef.current = true;
    try {
      await acceptVisibleEntries(snapshotRows, cleanOnly);
    } finally {
      bulkLockRef.current = false;
    }
  };

  const handleBulkReject = async () => {
    if (!isScopeReady || bulkActionBusy || bulkLockRef.current) return;
    const confirmedStagedIds = Array.from(
      new Set(stagedEntriesInView.flatMap((e) => e.pending_staged.map((c) => c.id))),
    );
    const confirmedRowsCount = stagedEntriesInView.length;
    const confirmedScopeLabel = loadedScopeLabel;
    if (confirmedStagedIds.length === 0) return;

    bulkLockRef.current = true;
    try {
      const choice = await useUiStore.getState().confirm({
        title: "Отклонить предложения?",
        message: `Область: ${confirmedScopeLabel}. Будет отклонено предложений: ${confirmedStagedIds.length} (строк: ${confirmedRowsCount}). Скрытые и новые предложения не будут затронуты.`,
        buttons: [
          {
            id: "reject",
            label: `Отклонить (${confirmedStagedIds.length})`,
            variant: "danger",
          },
          { id: "cancel", label: "Отмена" },
        ],
      });
      if (choice !== "reject") return;
      await rejectScope({ kind: "staged_ids", staged_ids: confirmedStagedIds });
    } finally {
      bulkLockRef.current = false;
    }
  };

  return (
    <div className="wb-wrap" data-testid="workbench-view">
      <WorkbenchSidebar />

      <section className="wb-editor">
        {/* Top Tools Row: Search + R5 Scope-Aware Bulk Actions + Inspector Toggle */}
        <div className="wb-tools-row">
          <div className="wb-search-box">
            <IconSearch size={13} />
            <input
              type="text"
              placeholder="Искать по проекту (FTS5)…"
              aria-label="Поиск по репликам"
              value={localSearch}
              onChange={(e) => setLocalSearch(e.target.value)}
              data-testid="wb-search-input"
            />
            {localSearch && (
              <button
                type="button"
                className="icon-btn"
                style={{ width: 20, height: 20 }}
                aria-label="Сбросить поиск"
                onClick={() => {
                  setLocalSearch("");
                  void setSearchQuery("");
                }}
              >
                <IconClose size={11} />
              </button>
            )}
          </div>

          {isScopeSynced && proposalsInViewCount > 0 && (
            <div className="wb-bulk-bar" data-testid="wb-bulk-bar">
              <span
                className="wb-bulk-scope"
                title={loadedScopeLabel}
                data-testid="wb-bulk-scope"
              >
                {loadedScopeLabel} · {proposalsInViewCount}
              </span>
              <button
                type="button"
                className="m3-btn success sm"
                disabled={!isScopeReady || bulkActionBusy || cleanEntriesInViewCount === 0}
                onClick={() => void handleBulkAccept(true)}
                title={`Принять чистые (QA OK, без конфликтов и конкурирующих вариантов) в области «${loadedScopeLabel}»: ${cleanEntriesInViewCount}`}
                data-testid="wb-accept-clean-btn"
              >
                <IconCheck size={11} /> Чистые ({cleanEntriesInViewCount})
              </button>
              <button
                type="button"
                className="m3-btn tonal sm"
                disabled={!isScopeReady || bulkActionBusy || acceptableAllCount === 0}
                onClick={() => void handleBulkAccept(false)}
                title={`Принять все без конфликтов и конкурирующих вариантов в области «${loadedScopeLabel}»: ${acceptableAllCount} строк`}
                data-testid="wb-accept-all-btn"
              >
                Принять все ({acceptableAllCount})
              </button>
              <button
                type="button"
                className="m3-btn ghost sm"
                disabled={!isScopeReady || bulkActionBusy || proposalsInViewCount === 0}
                onClick={() => void handleBulkReject()}
                title={`Отклонить предложения в области «${loadedScopeLabel}» (${proposalsInViewCount})`}
                data-testid="wb-reject-btn"
              >
                Отклонить
              </button>
            </div>
          )}

          <button
            type="button"
            className={`icon-btn ${inspectorOpen ? "active" : ""}`}
            title="Панель чата и инспектора (Ctrl+L)"
            aria-label="Панель чата и инспектора"
            aria-pressed={inspectorOpen}
            onClick={() => setInspectorOpen(!inspectorOpen)}
            data-testid="wb-inspector-toggle"
          >
            <IconPanelRight size={14} />
          </button>
        </div>

        {/* Filter Chips Strip */}
        <div className="wb-filters-row" role="tablist" aria-label="Фильтры строк">
          {filterChips.map((ch) => (
            <button
              key={ch.id}
              type="button"
              role="tab"
              aria-selected={filterPreset === ch.id && !isSearchActive}
              className={`wb-filter-chip ${filterPreset === ch.id && !isSearchActive ? "active" : ""}`}
              onClick={() => void setFilterPreset(ch.id)}
              data-testid={`wb-filter-${ch.id}`}
            >
              {ch.label}
            </button>
          ))}
        </div>

        {/* External Disk Modification Tripwire Banner */}
        {project.external_modified.length > 0 && (
          <div className="external-banner" data-testid="external-modified-banner">
            <span>
              Внешние изменения на диске ({project.external_modified.length}):{" "}
              {project.external_modified.slice(0, 3).join(", ")}
            </span>
            <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
              <button
                type="button"
                className="m3-btn tonal sm"
                onClick={() => void refreshFromGame()}
                title="Прочитать изменённые файлы заново. Файлы с вашими незаписанными правками останутся как есть."
                data-testid="external-refresh-btn"
              >
                Подтянуть в ReTR
              </button>
              {hasExternalConflict && (
                <button
                  type="button"
                  className="m3-btn danger sm"
                  onClick={() => void exportTl(true)}
                  title="Записать ваши правки поверх внешних изменений"
                  data-testid="external-overwrite-btn"
                >
                  Перезаписать при Sync
                </button>
              )}
            </div>
          </div>
        )}

        {/* Unmatched / Ambiguous Export Skipped Entries Banner (R2) */}
        {lastExportSkipped.length > 0 && (
          <div className="external-banner" data-testid="export-skipped-banner">
            <div style={{ display: "flex", flexDirection: "column", gap: 4, flex: 1 }}>
              <span>
                Не удалось записать при Sync ({lastExportSkipped.length}):{" "}
                {lastExportSkipped
                  .slice(0, 3)
                  .map(
                    (item) =>
                      `${item.rel_tl_path} #${item.order_index + 1}${item.tl_id ? ` (${item.tl_id})` : ""} — ${
                        item.reason === "ambiguous" ? "неоднозначное совпадение" : "не найдено в файле"
                      }`,
                  )
                  .join("; ")}
                {lastExportSkipped.length > 3 ? ` и ещё ${lastExportSkipped.length - 3}` : ""}
              </span>
              <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                {lastExportSkipped.slice(0, 3).map((item) => (
                  <button
                    key={`${item.file_id}-${item.entry_id}`}
                    type="button"
                    className="m3-btn ghost sm"
                    onClick={() => void jumpToEntry(item.file_id, item.entry_id, "all")}
                  >
                    Открыть {item.rel_tl_path} #{item.order_index + 1}
                  </button>
                ))}
              </div>
            </div>
            <button
              type="button"
              className="icon-btn"
              title="Скрыть уведомление"
              aria-label="Скрыть уведомление о пропущенных строках"
              onClick={clearLastExportSkipped}
            >
              <IconClose size={11} />
            </button>
          </div>
        )}

        {/* Table Column Header */}
        <div className="wb-thead" aria-hidden="true">
          <span>Строка</span>
          <span>Оригинал</span>
          <span>Перевод</span>
        </div>

        {/* Virtualized Entries Body */}
        <div className="entries-viewport" ref={parentRef}>
          {!isScopeSynced && !entriesError ? (
            <div className="hud-muted" style={{ padding: 16 }} data-testid="wb-loading-state">
              Загрузка строк…
            </div>
          ) : entriesError ? (
            <div className="wb-empty-state" data-testid="wb-error-state">
              <span className="hud-muted">Ошибка загрузки: {entriesError}</span>
              <button
                type="button"
                className="m3-btn ghost sm"
                onClick={() => void reloadEntries()}
              >
                Повторить
              </button>
            </div>
          ) : entries.length === 0 ? (
            <div className="wb-empty-state">
              <span className="hud-muted">По текущей выборке строк нет.</span>
              {(selectedFileId !== null || filterPreset !== "all" || isSearchActive) && (
                <button
                  type="button"
                  className="m3-btn ghost sm"
                  onClick={() => {
                    setLocalSearch("");
                    void resetWorkbenchFilters();
                  }}
                >
                  Показать весь проект
                </button>
              )}
            </div>
          ) : (
            <div
              style={{
                height: `${virtualizer.getTotalSize()}px`,
                width: "100%",
                position: "relative",
              }}
            >
              {virtualizer.getVirtualItems().map((vItem) => {
                const entry = entries[vItem.index];
                if (!entry) return null;
                const prev = vItem.index > 0 ? entries[vItem.index - 1] : null;
                const prevDirs = prev?.context?.stage_directions?.join("|") ?? "";
                const curDirs = entry.context?.stage_directions?.join("|") ?? "";
                const showStageStrip = curDirs !== "" && curDirs !== prevDirs;

                return (
                  <div
                    key={entry.id}
                    data-index={vItem.index}
                    ref={virtualizer.measureElement}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      transform: `translateY(${vItem.start}px)`,
                    }}
                  >
                    <EntryRowItem
                      entry={entry}
                      showStageStrip={showStageStrip}
                      isSelected={entry.id === selectedEntryId}
                    />
                  </div>
                );
              })}
            </div>
          )}
        </div>

        {/* Bottom Status Bar */}
        <div className="wb-status-bar" data-testid="wb-status-bar">
          <span
            className="wb-status-main"
            title={isScopeSynced ? loadedScopeLabel : requestedScopeLabel}
          >
            {entriesLoading || (!isScopeSynced && !entriesError)
              ? `Загрузка: ${requestedScopeLabel}…`
              : entriesError
                ? `Ошибка: ${requestedScopeLabel}`
                : `${loadedScopeLabel} · Строк: ${entries.length}${
                    ov.dirty_files_count > 0 ? ` · К записи файлов: ${ov.dirty_files_count}` : ""
                  }`}
          </span>
          <span className="wb-status-hint">Ctrl+Enter сохранить · Ctrl+K правка · Ctrl+S Sync</span>
        </div>
      </section>

      {/* Collapsible Right Panel (Agent Chat + Context/Bible/TM/QA Inspector) */}
      {inspectorOpen && <WorkbenchRightPanel selectedEntry={selectedEntry} />}
    </div>
  );
}
