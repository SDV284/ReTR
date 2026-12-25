import { useEffect, useRef, useState } from "react";
import { shortLangCode } from "../../utils/format";
import { pickProjectFolder } from "../../api/dialogs";
import type { BatchJobSummary, BatchMode } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { partitionSubagents } from "./SubagentsList";
import {
  IconBranch,
  IconChat,
  IconCheck,
  IconChevronDown,
  IconChevronRight,
  IconClose,
  IconExternal,
  IconFolder,
  IconLayers,
  IconPlus,
  IconTrash,
} from "../common/Icons";

function parseJobModeLabel(job: BatchJobSummary): string {
  try {
    const parsed = JSON.parse(job.config_json) as { mode?: BatchMode };
    const m = parsed.mode ?? "auto";
    if (m === "pipeline") return "Конвейер";
    if (m === "autonomous_agent") return "Агент";
  } catch {
    // ignore invalid config_json
  }
  return job.driver_kind === "builtin_api" ? "Конвейер" : "Агент";
}

export function ProjectsSidebar() {
  const sidebarCollapsed = useRetrStore((s) => s.sidebarCollapsed);
  const recentProjects = useRetrStore((s) => s.recentProjects);
  const project = useRetrStore((s) => s.project);
  const sessions = useRetrStore((s) => s.sessions);
  const batchJobs = useRetrStore((s) => s.batchJobs);
  const activeSessionId = useRetrStore((s) => s.activeSessionId);
  const streamingBySession = useRetrStore((s) => s.streamingBySession);
  const subagentsPanelOpen = useRetrStore((s) => s.subagentsPanelOpen);

  const inspectFolderForOpen = useRetrStore((s) => s.inspectFolderForOpen);
  const openProject = useRetrStore((s) => s.openProject);
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const removeRecentProject = useRetrStore((s) => s.removeRecentProject);
  const createSession = useRetrStore((s) => s.createSession);
  const selectSession = useRetrStore((s) => s.selectSession);
  const renameSession = useRetrStore((s) => s.renameSession);
  const deleteSession = useRetrStore((s) => s.deleteSession);
  const cancelAgentTurn = useRetrStore((s) => s.cancelAgentTurn);
  const toggleSubagentsPanel = useRetrStore((s) => s.toggleSubagentsPanel);
  const setBatchModalOpen = useRetrStore((s) => s.setBatchModalOpen);
  const pauseBatch = useRetrStore((s) => s.pauseBatch);
  const resumeBatch = useRetrStore((s) => s.resumeBatch);
  const cancelBatch = useRetrStore((s) => s.cancelBatch);

  const [activeExpanded, setActiveExpanded] = useState(true);
  const [renamingSessionId, setRenamingSessionId] = useState<number | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [expandedBatchIds, setExpandedBatchIds] = useState<Record<number, boolean>>({});
  const [projectMenuRoot, setProjectMenuRoot] = useState<string | null>(null);
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setActiveExpanded(true);
    setProjectMenuRoot(null);
  }, [project?.game_root, project?.target_lang]);

  useEffect(() => {
    if (!projectMenuRoot) return;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setProjectMenuRoot(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setProjectMenuRoot(null);
    };
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [projectMenuRoot]);

  if (sidebarCollapsed) return null;

  const toggleBatchExpand = (jobId: number, defaultExpanded: boolean) => {
    setExpandedBatchIds((prev) => ({
      ...prev,
      [jobId]: !(prev[jobId] ?? defaultExpanded),
    }));
  };

  const startRename = (id: number, currentTitle: string) => {
    setRenamingSessionId(id);
    setRenameDraft(currentTitle);
  };

  const commitRename = async () => {
    if (renamingSessionId === null) return;
    const id = renamingSessionId;
    const next = renameDraft.trim();
    setRenamingSessionId(null);
    if (next) {
      await renameSession(id, next);
    }
  };

  const handleAdd = async () => {
    const folder = await pickProjectFolder();
    if (folder) await inspectFolderForOpen(folder);
  };

  const mainSessions = sessions.filter((s) => s.kind === "main");
  const subagentsByParent = new Map<number, typeof sessions>();
  const workersByBatchJob = new Map<number, typeof sessions>();
  for (const s of sessions) {
    if (s.kind === "batch_worker" && s.batch_job_id !== null) {
      const list = workersByBatchJob.get(s.batch_job_id) ?? [];
      list.push(s);
      workersByBatchJob.set(s.batch_job_id, list);
    } else if (s.kind === "subagent" && s.parent_session_id !== null) {
      const list = subagentsByParent.get(s.parent_session_id) ?? [];
      list.push(s);
      subagentsByParent.set(s.parent_session_id, list);
    }
  }
  const { running: runningSubagents, all: allSubagents } = partitionSubagents(
    sessions,
    streamingBySession,
  );
  const runningSubagentsCount = runningSubagents.length;

  // Ensure active project always appears in the tree even if recentProjects hasn't refreshed yet
  const projectList = (() => {
    if (!project) return recentProjects;
    const existsInList = recentProjects.some(
      (r) => r.game_root.toLowerCase() === project.game_root.toLowerCase(),
    );
    if (existsInList) return recentProjects;
    return [
      {
        game_root: project.game_root,
        name: project.name,
        target_lang: project.target_lang,
        last_opened_at: Math.floor(Date.now() / 1000),
        exists: true,
        overview: project.overview,
      },
      ...recentProjects,
    ];
  })();

  const ov = project?.overview ?? null;
  const totalEntries = ov?.total_entries ?? 0;
  const translatedEntries = totalEntries - (ov?.untranslated_count ?? 0);
  const progressPct = totalEntries > 0 ? Math.round((translatedEntries / totalEntries) * 100) : 0;

  const activeBatch = batchJobs.find((j) =>
    ["running", "paused", "rate_limited"].includes(j.status),
  );

  return (
    <aside className="sidebar-projects" aria-label="Проекты переводов" data-testid="projects-sidebar">
      <div className="sb-head">
        <span className="sb-title">Проекты</span>
        <button
          type="button"
          className="icon-btn"
          title="Открыть проект Ren'Py"
          aria-label="Открыть проект"
          onClick={() => void handleAdd()}
          data-testid="sidebar-open-project-btn"
        >
          <IconFolder size={14} />
        </button>
      </div>

      <div className="sb-tree">
        {projectList.length === 0 ? (
          <div className="hud-muted" style={{ padding: "8px 10px", lineHeight: 1.5 }}>
            Откройте папку игры Ren&apos;Py, чтобы работать с чатами и задачами.
          </div>
        ) : (
          projectList.map((item) => {
            const isActive =
              project !== null &&
              project.game_root.toLowerCase() === item.game_root.toLowerCase();
            const isOpen = isActive && activeExpanded;
            const isMenuOpen = projectMenuRoot === item.game_root;

            return (
              <div
                key={item.game_root}
                className={`sb-project ${isActive ? "active" : ""}`}
                data-testid={`sidebar-project-${item.name}`}
              >
                <div className="sb-project-row">
                  <button
                    type="button"
                    className="sb-project-title"
                    title={item.game_root}
                    aria-expanded={isActive ? isOpen : false}
                    onClick={() => {
                      if (isActive) {
                        setActiveExpanded((v) => !v);
                      } else {
                        void openProject(item.game_root, item.target_lang);
                      }
                    }}
                  >
                    {isOpen ? <IconChevronDown size={12} /> : <IconChevronRight size={12} />}
                    <span className="sb-project-name">{item.name}</span>
                  </button>

                  <div className="sb-project-actions">
                    {isActive && (
                      <>
                        <button
                          type="button"
                          className="sb-lang-btn"
                          title={`Язык перевода: tl/${project.target_lang}. Нажмите для переключения языка или действий проекта`}
                          aria-label={`Меню проекта ${item.name}`}
                          aria-expanded={isMenuOpen}
                          onClick={(e) => {
                            e.stopPropagation();
                            setProjectMenuRoot(isMenuOpen ? null : item.game_root);
                          }}
                          data-testid="project-menu-btn"
                        >
                          {shortLangCode(project.target_lang)}
                        </button>
                        <button
                          type="button"
                          className="icon-btn sb-mini-btn"
                          title="Новый чат"
                          aria-label="Новый чат"
                          onClick={(e) => {
                            e.stopPropagation();
                            setActiveExpanded(true);
                            void createSession();
                          }}
                          data-testid="new-session-btn"
                        >
                          <IconPlus size={13} />
                        </button>
                      </>
                    )}
                    {!isActive && (
                      <button
                        type="button"
                        className="icon-btn sb-mini-btn sb-hover-only"
                        title="Убрать из списка"
                        aria-label={`Убрать ${item.name} из списка`}
                        onClick={(e) => {
                          e.stopPropagation();
                          void removeRecentProject(item.game_root);
                        }}
                      >
                        <IconClose size={11} />
                      </button>
                    )}
                  </div>
                </div>

                {isActive && isMenuOpen && project && (
                  <div
                    ref={menuRef}
                    className="sb-project-menu"
                    role="menu"
                    aria-label="Меню проекта"
                    data-testid="project-menu-popover"
                  >
                    <div className="sb-menu-label">Язык перевода (tl/)</div>
                    {(project.available_langs.length > 0
                      ? project.available_langs
                      : [project.target_lang]
                    ).map((lang) => {
                      const isCurLang =
                        lang.toLowerCase() === project.target_lang.toLowerCase();
                      return (
                        <button
                          key={lang}
                          type="button"
                          role="menuitemradio"
                          aria-checked={isCurLang}
                          className={`sb-menu-item ${isCurLang ? "active" : ""}`}
                          onClick={() => {
                            setProjectMenuRoot(null);
                            if (!isCurLang) {
                              void openProject(project.game_root, lang);
                            }
                          }}
                        >
                          <span>tl/{lang}</span>
                          {isCurLang && <IconCheck size={12} />}
                        </button>
                      );
                    })}
                    <div className="sb-menu-sep" />
                    <button
                      type="button"
                      role="menuitem"
                      className="sb-menu-item"
                      onClick={() => {
                        setProjectMenuRoot(null);
                        void openInExplorer(project.game_root);
                      }}
                    >
                      <span className="sb-menu-item-icon">
                        <IconExternal size={12} /> Открыть в проводнике
                      </span>
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="sb-menu-item danger"
                      onClick={() => {
                        setProjectMenuRoot(null);
                        void removeRecentProject(project.game_root);
                      }}
                    >
                      <span className="sb-menu-item-icon">
                        <IconTrash size={12} /> Убрать из списка
                      </span>
                    </button>
                  </div>
                )}

                {/* Chats & subagents tree inside the active expanded project */}
                {isOpen && (
                  <div className="sb-sessions" role="group" aria-label={`Чаты ${item.name}`}>
                    {mainSessions.map((sess) => {
                      const isSel = activeSessionId === sess.id;
                      const isRunning =
                        sess.status === "running" || Boolean(streamingBySession[sess.id]);
                      const children = subagentsByParent.get(sess.id) ?? [];

                      return (
                        <div key={sess.id}>
                          <div
                            className={`sb-item sb-chat-item ${isSel ? "sel" : ""}`}
                            onClick={() => {
                              if (renamingSessionId !== sess.id) void selectSession(sess.id);
                            }}
                            onDoubleClick={(e) => {
                              e.stopPropagation();
                              startRename(sess.id, sess.title);
                            }}
                            role="button"
                            tabIndex={0}
                            onKeyDown={(e) => {
                              if (
                                (e.key === "Enter" || e.key === " ") &&
                                renamingSessionId !== sess.id
                              ) {
                                e.preventDefault();
                                void selectSession(sess.id);
                              }
                            }}
                            data-testid={`sidebar-session-${sess.id}`}
                          >
                            <IconChat size={13} className="sb-item-ic" />
                            {renamingSessionId === sess.id ? (
                              <input
                                className="m3-input sb-rename-input"
                                value={renameDraft}
                                autoFocus
                                data-testid={`rename-session-input-${sess.id}`}
                                onClick={(e) => e.stopPropagation()}
                                onChange={(e) => setRenameDraft(e.target.value)}
                                onBlur={() => void commitRename()}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter") {
                                    e.preventDefault();
                                    void commitRename();
                                  } else if (e.key === "Escape") {
                                    e.preventDefault();
                                    setRenamingSessionId(null);
                                  }
                                }}
                              />
                            ) : (
                              <>
                                <span
                                  className="sb-item-label"
                                  title={`${sess.title} (двойной клик — переименовать)`}
                                >
                                  {sess.title}
                                </span>
                                <span className="sb-item-tail">
                                  {isRunning && <i className="sb-pulse" aria-label="Работает" />}
                                  <button
                                    type="button"
                                    className="sb-inline-act"
                                    title="Переименовать чат"
                                    aria-label={`Переименовать сессию ${sess.title}`}
                                    data-testid={`rename-session-btn-${sess.id}`}
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      startRename(sess.id, sess.title);
                                    }}
                                  >
                                    ✎
                                  </button>
                                  {mainSessions.length > 1 && (
                                    <button
                                      type="button"
                                      className="sb-inline-act"
                                      title="Удалить чат"
                                      aria-label={`Удалить сессию ${sess.title}`}
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        void deleteSession(sess.id);
                                      }}
                                    >
                                      ×
                                    </button>
                                  )}
                                </span>
                              </>
                            )}
                          </div>

                          {/* Nested child subagents */}
                          {children.map((ch) => {
                            const chRunning =
                              ch.status === "running" || Boolean(streamingBySession[ch.id]);
                            return (
                              <div
                                key={ch.id}
                                role="button"
                                tabIndex={0}
                                className={`sb-item sb-child-item ${activeSessionId === ch.id ? "sel" : ""}`}
                                onClick={() => void selectSession(ch.id)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter" || e.key === " ") {
                                    e.preventDefault();
                                    void selectSession(ch.id);
                                  }
                                }}
                                data-testid={`sidebar-subagent-${ch.id}`}
                              >
                                <IconBranch size={12} className="sb-item-ic" />
                                <span className="sb-item-label" title={ch.title}>
                                  {ch.title}
                                </span>
                                <span className="sb-item-tail">
                                  {chRunning && <i className="sb-pulse" />}
                                  {chRunning && (
                                    <button
                                      type="button"
                                      className="sb-inline-act always"
                                      title="Остановить субагента"
                                      aria-label={`Остановить субагента ${ch.title}`}
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        void cancelAgentTurn(ch.id);
                                      }}
                                    >
                                      ■
                                    </button>
                                  )}
                                </span>
                              </div>
                            );
                          })}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>

      {/* Tasks group: Subagents + Batch translation */}
      {project && (
        <div className="sb-taskgroup" data-testid="sidebar-batch-section">
          <div className="sb-head sb-head-compact">
            <span className="sb-title">Задачи</span>
          </div>

          <button
            type="button"
            className={`sb-item ${subagentsPanelOpen ? "sel" : ""} ${runningSubagentsCount > 0 ? "has-active-task" : ""}`}
            aria-expanded={subagentsPanelOpen}
            aria-controls="agent-subagents-panel"
            title={
              runningSubagentsCount > 0
                ? `Субагенты: работают ${runningSubagentsCount} (всего ${allSubagents.length})`
                : `Субагенты (${allSubagents.length})`
            }
            onClick={toggleSubagentsPanel}
            data-testid="sidebar-subagents-btn"
          >
            <IconBranch size={14} className="sb-item-ic" />
            <span className="sb-item-label">Субагенты</span>
            <span className="sb-item-tail">
              {runningSubagentsCount > 0 && <i className="sb-pulse" aria-hidden="true" />}
              <span
                className={`sb-task-count ${runningSubagentsCount > 0 ? "running" : ""}`}
                aria-label={`Работающих субагентов: ${runningSubagentsCount}`}
                data-testid="sidebar-subagents-count"
              >
                {runningSubagentsCount}
              </span>
            </span>
          </button>

          <button
            type="button"
            className={`sb-item ${activeBatch ? "has-active-task" : ""}`}
            onClick={() => setBatchModalOpen(true)}
            data-testid="batch-menu-btn"
          >
            <IconLayers size={14} className="sb-item-ic" />
            <span className="sb-item-label">
              {activeBatch
                ? `${activeBatch.status === "paused" ? "Пауза" : "Перевод"} · ${activeBatch.done_chunks}/${activeBatch.total_chunks}`
                : "Батч-перевод"}
            </span>
            {activeBatch?.status === "running" && <i className="sb-pulse" />}
          </button>

          {batchJobs.length > 0 && (
            <div className="sb-batch-list">
              {batchJobs.slice(0, 5).map((job) => {
                const workers = workersByBatchJob.get(job.id) ?? [];
                const isJobActive = ["running", "paused", "rate_limited"].includes(job.status);
                const isExpanded = expandedBatchIds[job.id] ?? job.status === "running";
                const modeLabel = parseJobModeLabel(job);

                return (
                  <div
                    key={job.id}
                    className={`sb-batch-card ${isJobActive ? "active" : ""}`}
                    data-testid={`sidebar-batch-job-${job.id}`}
                  >
                    <div
                      className="sb-batch-head"
                      role="button"
                      tabIndex={0}
                      onClick={() => toggleBatchExpand(job.id, job.status === "running")}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          toggleBatchExpand(job.id, job.status === "running");
                        }
                      }}
                    >
                      <span className="sb-batch-title">
                        <span className="sb-batch-caret">{isExpanded ? "▾" : "▸"}</span>
                        <span>Батч #{job.id}</span>
                        <span className="sb-batch-mode">{job.status === "failed" ? "Ошибка" : modeLabel}</span>
                      </span>
                      <span className="sb-batch-right">
                        <span className="hud-mono" style={{ fontSize: 10.5 }}>
                          {job.done_chunks}/{job.total_chunks}
                        </span>
                        {job.status === "running" && <i className="sb-pulse" />}
                        {job.status === "running" ? (
                          <button
                            type="button"
                            className="sb-inline-act always"
                            title="Пауза батча"
                            aria-label="Пауза батча"
                            onClick={(e) => {
                              e.stopPropagation();
                              void pauseBatch(job.id);
                            }}
                          >
                            ⏸
                          </button>
                        ) : isJobActive || job.status === "failed" ? (
                          <button
                            type="button"
                            className="sb-inline-act always"
                            title={job.status === "failed" ? "Повторить незавершённые части" : "Продолжить батч"}
                            aria-label={job.status === "failed" ? "Повторить незавершённые части" : "Продолжить батч"}
                            onClick={(e) => {
                              e.stopPropagation();
                              void resumeBatch(job.id);
                            }}
                          >
                            ▶
                          </button>
                        ) : null}
                        {isJobActive && (
                          <button
                            type="button"
                            className="sb-inline-act always"
                            title="Отменить батч"
                            aria-label="Отменить батч"
                            onClick={(e) => {
                              e.stopPropagation();
                              void cancelBatch(job.id);
                            }}
                          >
                            ×
                          </button>
                        )}
                      </span>
                    </div>

                    {isExpanded && workers.length > 0 && (
                      <div className="sb-batch-workers">
                        {workers.map((w) => {
                          const wRunning =
                            w.status === "running" || Boolean(streamingBySession[w.id]);
                          return (
                            <div
                              key={w.id}
                              role="button"
                              tabIndex={0}
                              className={`sb-item sb-child-item ${activeSessionId === w.id ? "sel" : ""}`}
                              onClick={() => void selectSession(w.id)}
                              onKeyDown={(e) => {
                                if (e.key === "Enter" || e.key === " ") {
                                  e.preventDefault();
                                  void selectSession(w.id);
                                }
                              }}
                              data-testid={`sidebar-batch-worker-${w.id}`}
                            >
                              <IconBranch size={12} className="sb-item-ic" />
                              <span className="sb-item-label" title={w.title}>
                                {w.title}
                              </span>
                              <span className="sb-item-tail">
                                {wRunning && <i className="sb-pulse" />}
                                {w.status === "completed" && (
                                  <span className="sb-status-ok">✓</span>
                                )}
                                {w.status === "failed" && <span className="sb-status-err">!</span>}
                              </span>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* Active project translation progress */}
      {project && ov && (
        <div className="sb-progressbox" data-testid="sidebar-progress">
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
