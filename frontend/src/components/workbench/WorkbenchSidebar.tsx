import { useMemo, useState } from "react";
import type { CheckpointRow } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import {
  IconAlert,
  IconArrowLeft,
  IconBranch,
  IconFile,
  IconFolder,
  IconHistory,
  IconSync,
  IconTrash,
} from "../common/Icons";

function shortLangCode(lang: string | null | undefined): string {
  const raw = (lang ?? "").trim().toLowerCase();
  if (!raw) return "—";
  if (raw.startsWith("ru")) return "RU";
  if (raw.startsWith("en")) return "EN";
  if (raw.startsWith("es")) return "ES";
  if (raw.startsWith("de")) return "DE";
  if (raw.startsWith("fr")) return "FR";
  if (raw.startsWith("ja") || raw.startsWith("jp")) return "JA";
  if (raw.startsWith("zh") || raw.startsWith("cn")) return "ZH";
  if (raw.startsWith("ko")) return "KO";
  if (raw.startsWith("uk")) return "UK";
  return raw.slice(0, 3).toUpperCase();
}

export function WorkbenchSidebar() {
  const sidebarCollapsed = useRetrStore((s) => s.sidebarCollapsed);
  const project = useRetrStore((s) => s.project);
  const scenes = useRetrStore((s) => s.scenes);
  const workbenchTab = useRetrStore((s) => s.workbenchTab);
  const selectedFileId = useRetrStore((s) => s.selectedFileId);
  const selectedSceneLabel = useRetrStore((s) => s.selectedSceneLabel);
  const qaEntries = useRetrStore((s) => s.qaEntries);
  const qaRules = useRetrStore((s) => s.qaRules);

  const setUiMode = useRetrStore((s) => s.setUiMode);
  const setWorkbenchTab = useRetrStore((s) => s.setWorkbenchTab);
  const selectFile = useRetrStore((s) => s.selectFile);
  const jumpToEntry = useRetrStore((s) => s.jumpToEntry);
  const rollbackCheckpoint = useRetrStore((s) => s.rollbackCheckpoint);
  const recomputeQa = useRetrStore((s) => s.recomputeQa);
  const resolveQaIssue = useRetrStore((s) => s.resolveQaIssue);
  const upsertQaRule = useRetrStore((s) => s.upsertQaRule);
  const deleteQaRule = useRetrStore((s) => s.deleteQaRule);

  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);

  const [showRules, setShowRules] = useState(false);

  const handleConfirmRollback = async (cp: CheckpointRow) => {
    const message =
      cp.kind === "bible"
        ? `Откатить чекпоинт Библии «${cp.label}» (изменений: ${cp.items_count})?`
        : `Откатить чекпоинт «${cp.label}» (строк: ${cp.items_count})? Если строки уже редактировались вручную позже, откат будет безопасно отменён без потери ваших правок.`;
    const choice = await useUiStore.getState().confirm({
      title: "Откатить чекпоинт?",
      message,
      buttons: [
        { id: "rollback", label: "Откатить", variant: "danger" },
        { id: "cancel", label: "Отмена" },
      ],
    });
    if (choice !== "rollback") return;
    await rollbackCheckpoint(cp.id);
  };

  const fileNameById = useMemo(() => {
    const map = new Map<number, string>();
    for (const f of project?.files ?? []) map.set(f.id, f.rel_tl_path);
    return map;
  }, [project?.files]);

  const scenesByFile = useMemo(() => {
    const map = new Map<number, typeof scenes>();
    for (const sc of scenes) {
      const list = map.get(sc.file_id) ?? [];
      list.push(sc);
      map.set(sc.file_id, list);
    }
    return map;
  }, [scenes]);

  if (sidebarCollapsed) return null;

  const activeTab = workbenchTab === "bible" ? "files" : workbenchTab;
  const ov = project?.overview ?? null;
  const qaTotal = (ov?.qa_error_count ?? 0) + (ov?.qa_warning_count ?? 0);
  const totalEntries = ov?.total_entries ?? 0;
  const translatedEntries = totalEntries - (ov?.untranslated_count ?? 0);
  const progressPct = totalEntries > 0 ? Math.round((translatedEntries / totalEntries) * 100) : 0;

  return (
    <aside className="wb-side" aria-label="Навигация Workbench" data-testid="workbench-sidebar">
      {/* Top header: label + back to projects */}
      <div className="sb-head">
        <span className="sb-title">
          {activeTab === "files"
            ? "Файлы"
            : activeTab === "qa"
              ? `QA (${qaEntries.length})`
              : "История"}
        </span>
        <button
          type="button"
          className="wb-back-proj-btn"
          onClick={() => setUiMode("agent")}
          title="Вернуться к проектам и чатам Agent"
        >
          <IconArrowLeft size={12} /> Проекты
        </button>
      </div>

      {/* Active project name */}
      {project && (
        <div className="wb-proj-name" title={project.game_root}>
          {project.name}
        </div>
      )}

      {/* Compact section switcher: Files / QA / History */}
      <div className="wb-nav-tabs" role="tablist" aria-label="Разделы навигации Workbench">
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "files"}
          className={`wb-nav-tab ${activeTab === "files" ? "active" : ""}`}
          onClick={() => setWorkbenchTab("files")}
          data-testid="wb-nav-files"
        >
          <IconFolder size={13} />
          <span>Файлы</span>
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "qa"}
          className={`wb-nav-tab ${activeTab === "qa" ? "active" : ""}`}
          onClick={() => setWorkbenchTab("qa")}
          data-testid="wb-nav-qa"
        >
          <IconAlert size={13} />
          <span>QA</span>
          {qaTotal > 0 && <span className="wb-nav-badge">{qaTotal}</span>}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "checkpoints"}
          className={`wb-nav-tab ${activeTab === "checkpoints" ? "active" : ""}`}
          onClick={() => setWorkbenchTab("checkpoints")}
          data-testid="wb-nav-history"
        >
          <IconHistory size={13} />
          <span>История</span>
        </button>
      </div>

      {/* Tab: Files & Scenes */}
      {activeTab === "files" && (
        <div className="wb-side-body">
          <button
            type="button"
            className="sb-item"
            onClick={() => void refreshFromGame()}
            title="Записать ваши правки, затем найти новые строки игры и внешние изменения в game/tl"
            data-testid="wb-refresh-from-game"
          >
            <IconSync size={13} className="sb-item-ic" />
            <span className="sb-item-label">Обновить из игры</span>
          </button>
          <button
            type="button"
            className={`sb-item ${selectedFileId === null ? "sel" : ""}`}
            onClick={() => void selectFile(null, undefined)}
            data-testid="wb-file-all"
          >
            <IconFolder size={13} className="sb-item-ic" />
            <span className="sb-item-label">Все файлы</span>
            <span className="wb-tree-meta">{project?.overview.total_entries ?? 0}</span>
          </button>

          {(project?.files ?? []).map((f) => {
            const isActiveFile = selectedFileId === f.id;
            const fileScenes = scenesByFile.get(f.id) ?? [];
            const pct =
              f.total_entries > 0
                ? Math.round(((f.total_entries - f.untranslated_count) / f.total_entries) * 100)
                : 100;
            return (
              <div key={f.id}>
                <button
                  type="button"
                  className={`sb-item ${isActiveFile && selectedSceneLabel === undefined ? "sel" : ""}`}
                  onClick={() => void selectFile(f.id, undefined)}
                  title={f.rel_tl_path}
                  data-testid={`wb-file-${f.id}`}
                >
                  <IconFile size={13} className="sb-item-ic" />
                  <span className="sb-item-label">{f.rel_tl_path}</span>
                  <span className="wb-tree-tail">
                    {f.pending_staged_count > 0 && (
                      <span className="badge staged">+{f.pending_staged_count}</span>
                    )}
                    {f.qa_issue_count > 0 && (
                      <span className="badge warn">⚠{f.qa_issue_count}</span>
                    )}
                    {f.pending_staged_count === 0 && f.qa_issue_count === 0 && (
                      <span className="wb-tree-meta">
                        {f.disk_sha256 === "" ? "нет на диске" : pct === 100 ? "✓" : `${pct}%`}
                      </span>
                    )}
                    {f.dirty_export && (
                      <i className="wb-dirty-dot" title="Не синхронизировано на диск" />
                    )}
                  </span>
                </button>

                {isActiveFile && fileScenes.length > 0 && (
                  <div className="wb-scene-list">
                    {fileScenes.map((sc, idx) => {
                      const labelKey = sc.scene_label ?? "__global__";
                      const isSceneActive =
                        selectedSceneLabel !== undefined &&
                        selectedSceneLabel === sc.scene_label;
                      return (
                        <button
                          key={`${labelKey}-${idx}`}
                          type="button"
                          className={`sb-item sb-child-item ${isSceneActive ? "sel" : ""}`}
                          onClick={() => void selectFile(f.id, sc.scene_label)}
                          data-testid={`wb-scene-${f.id}-${labelKey}`}
                        >
                          <IconBranch size={12} className="sb-item-ic" />
                          <span className="sb-item-label">
                            {sc.scene_label ?? "(без метки / strings)"}
                          </span>
                          <span className="wb-tree-tail">
                            {sc.pending_staged_count > 0 && (
                              <span className="badge staged">+{sc.pending_staged_count}</span>
                            )}
                            {sc.qa_issue_count > 0 && (
                              <span className="badge warn">{sc.qa_issue_count}</span>
                            )}
                          </span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Tab: QA Linter & Suppression Rules */}
      {activeTab === "qa" && (
        <>
          <div className="wb-qa-subbar">
            <button
              type="button"
              className={`m3-btn ${showRules ? "primary" : "ghost"} sm`}
              onClick={() => setShowRules((v) => !v)}
            >
              Правила ({qaRules.length})
            </button>
            <button
              type="button"
              className="m3-btn ghost sm"
              title="Пересчитать QA по проекту"
              onClick={() => void recomputeQa()}
            >
              ↻ Пересчитать
            </button>
          </div>
          <div className="wb-side-body">
            {showRules ? (
              qaRules.length === 0 ? (
                <div className="hud-muted" style={{ padding: 8 }}>
                  Правил исключений QA пока нет. Их можно добавить кнопкой «+ Правило» на
                  предупреждении или через агента.
                </div>
              ) : (
                qaRules.map((r) => (
                  <div key={r.id} className="bible-card">
                    <div className="hud-row">
                      <span className="badge primary">{r.qa_code}</span>
                      <span className="badge">{r.created_by}</span>
                      <button
                        type="button"
                        className="icon-btn"
                        title="Удалить правило"
                        onClick={() => void deleteQaRule(r.id)}
                      >
                        <IconTrash size={11} />
                      </button>
                    </div>
                    <div className="hud-mono">
                      {r.scope}
                      {r.scope_value ? `:${r.scope_value}` : ""} · {r.pattern_type}=
                      {r.pattern_value}
                    </div>
                    <div className="hud-muted">{r.reason}</div>
                  </div>
                ))
              )
            ) : qaEntries.length === 0 ? (
              <div className="hud-muted" style={{ padding: 8 }}>
                Ошибок и предупреждений QA не найдено.
              </div>
            ) : (
              qaEntries.map((row) => {
                const first = row.qa_issues[0];
                return (
                  <div key={row.id} className="qa-item">
                    <div
                      style={{ cursor: "pointer" }}
                      onClick={() => void jumpToEntry(row.file_id, row.id, "all")}
                    >
                      <div className="hud-row">
                        <span className={`badge ${row.qa_status === "error" ? "err" : "warn"}`}>
                          {first?.code ?? row.qa_status}
                        </span>
                        <span className="hud-mono">
                          {fileNameById.get(row.file_id) ?? `#${row.file_id}`}
                        </span>
                      </div>
                      <div style={{ fontSize: 11.5, color: "var(--text)", marginTop: 3 }}>
                        {first?.message ?? row.current_text}
                      </div>
                    </div>

                    {first && (
                      <div style={{ display: "flex", gap: 4, marginTop: 4, flexWrap: "wrap" }}>
                        <button
                          type="button"
                          className="mini-act ok"
                          onClick={() =>
                            void resolveQaIssue(row.id, first.code, "resolved", "Проверено вручную")
                          }
                        >
                          ✓ Резолвить
                        </button>
                        <button
                          type="button"
                          className="mini-act"
                          onClick={() =>
                            void resolveQaIssue(row.id, first.code, "ignore", "Игнор вручную")
                          }
                        >
                          Игнор
                        </button>
                        {first.severity === "warning" && (
                          <button
                            type="button"
                            className="mini-act"
                            title="Создать проектное правило исключения для этого оригинала"
                            onClick={() =>
                              void upsertQaRule({
                                qa_code: first.code,
                                scope: "project",
                                scope_value: null,
                                pattern_type: "exact_orig",
                                pattern_value: row.original_text,
                                reason: "Добавлено из панели QA",
                                enabled: true,
                              })
                            }
                          >
                            + Правило
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                );
              })
            )}
          </div>
        </>
      )}

      {/* Tab: History / Checkpoints */}
      {activeTab === "checkpoints" && (
        <div className="wb-side-body">
          {(project?.checkpoints ?? []).length === 0 ? (
            <div className="hud-muted" style={{ padding: 8 }}>
              История чекпоинтов пока пуста. Каждое принятие правок и изменение Библии создаёт точку
              отката.
            </div>
          ) : (
            (project?.checkpoints ?? []).map((cp) => (
              <div key={cp.id} className="cp-item">
                <div className="cp-meta">
                  <span className="cp-label" title={cp.label}>
                    {cp.label}
                  </span>
                  <span className="hud-muted">
                    {cp.kind === "bible" ? "Библия / QA" : "Реплики"} · {cp.items_count}
                  </span>
                </div>
                <button
                  type="button"
                  className="m3-btn tonal sm"
                  title="Откатить чекпоинт"
                  data-testid={`cp-rollback-${cp.id}`}
                  onClick={() => void handleConfirmRollback(cp)}
                >
                  ↺
                </button>
              </div>
            ))
          )}
        </div>
      )}

      {/* Bottom project progress */}
      {project && ov && (
        <div className="sb-progressbox">
          <div className="sb-progress-pair">
            <span>Переведено</span>
            <strong>{progressPct}%</strong>
          </div>
          <div className="bargraph">
            <i style={{ width: `${progressPct}%` }} />
          </div>
          <div className="sb-progress-pair sb-progress-meta">
            <span>
              {translatedEntries} / {totalEntries}
            </span>
            <span>
              {shortLangCode(ov.source_lang)} → {shortLangCode(project.target_lang)}
            </span>
          </div>
        </div>
      )}
    </aside>
  );
}
