import { useMemo, useState } from "react";
import { t } from "../../i18n";
import { pickProjectFolder } from "../../api/dialogs";
import type {
  BatchJobSummary,
  ChatSessionRow,
  LineProgress,
  RecentProjectSummary,
} from "../../api/types";
import { chatTitle, useRetrStore } from "../../store/retr";
import { shortLangCode } from "../../utils/format";
import { IconFolder, IconPlus } from "../common/Icons";
import { ActionMenu, ProgressBar } from "../common/parts";

export function isActiveBatch(job: BatchJobSummary): boolean {
  return ["running", "paused", "rate_limited"].includes(job.status);
}

function percent(p: LineProgress | undefined): number | null {
  if (!p) return null;
  const total = p.approved + p.draft + p.staged + p.untranslated;
  return total > 0 ? Math.floor(((total - p.untranslated) / total) * 100) : null;
}

const sameRoot = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Проекты и чаты открытого проекта. Свёрнутая панель оставляет узкий столбик проектов. */
export function ProjectsSidebar() {
  const collapsed = useRetrStore((s) => s.sidebarCollapsed);
  const recentProjects = useRetrStore((s) => s.recentProjects);
  const project = useRetrStore((s) => s.project);
  const inspectFolderForOpen = useRetrStore((s) => s.inspectFolderForOpen);
  const openProject = useRetrStore((s) => s.openProject);

  // Открытый проект есть в дереве, даже если список недавних ещё не обновился.
  const projects = useMemo<RecentProjectSummary[]>(() => {
    if (!project || recentProjects.some((r) => sameRoot(r.game_root, project.game_root))) {
      return recentProjects;
    }
    const { game_root, name, target_lang, overview } = project;
    return [
      { game_root, name, target_lang, overview, last_opened_at: 0, exists: true },
      ...recentProjects,
    ];
  }, [project, recentProjects]);

  const isActive = (p: RecentProjectSummary) =>
    project !== null && sameRoot(p.game_root, project.game_root);

  const addButton = (
    <button
      type="button"
      className="tool"
      title={t("Открыть игру")}
      aria-label={t("Открыть игру")}
      onClick={async () => {
        const folder = await pickProjectFolder();
        if (folder) await inspectFolderForOpen(folder);
      }}
      data-testid="sidebar-open-project-btn"
    >
      <IconFolder size={16} />
    </button>
  );

  if (collapsed) {
    return (
      <aside className="projects is-mini" aria-label={t("Проекты")} data-testid="projects-sidebar">
        {projects.map((p) => {
          const active = isActive(p);
          const progress = (active ? project?.overview : p.overview)?.progress;
          return (
            <button
              key={p.game_root}
              type="button"
              className="project-mini"
              title={p.name}
              aria-label={p.name}
              aria-current={active || undefined}
              onClick={() =>
                void openProject(p.game_root, active ? project?.target_lang : p.target_lang)
              }
            >
              {initials(p.name)}
              {progress && <ProgressBar progress={progress} />}
            </button>
          );
        })}
        {addButton}
      </aside>
    );
  }

  return (
    <aside className="projects" aria-label={t("Проекты")} data-testid="projects-sidebar">
      <header>
        <h2>{t("Проекты")}</h2>
        {addButton}
      </header>
      <div className="projects-list">
        {projects.length === 0 && <p className="tool-note">{t("Здесь появятся открытые игры.")}</p>}
        {projects.map((p) =>
          isActive(p) ? (
            <ActiveProject key={p.game_root} />
          ) : (
            <button
              key={p.game_root}
              type="button"
              className="project-head"
              title={p.game_root}
              aria-label={p.name}
              onClick={() => void openProject(p.game_root, p.target_lang)}
              data-testid={`sidebar-project-${p.name}`}
            >
              <ProjectTitle
                name={p.name}
                lang={p.target_lang}
                progress={p.overview?.progress}
                missing={!p.exists}
              />
            </button>
          ),
        )}
      </div>
      {project && <BatchLine />}
    </aside>
  );
}

/** «SummerNotes» → SN, «night» → NI. */
function initials(name: string): string {
  const words = name.match(/\p{Lu}?[\p{Ll}\d]+|\p{Lu}+/gu) ?? [name];
  const letters = words.length > 1 ? words[0][0] + words[1][0] : words[0].slice(0, 2);
  return letters.toUpperCase();
}

function ProjectTitle({
  name,
  lang,
  progress,
  missing,
}: {
  name: string;
  lang: string;
  progress?: LineProgress;
  missing?: boolean;
}) {
  const pct = percent(progress);
  return (
    <>
      <strong>{name}</strong>
      <small className={missing ? "is-warning" : ""}>
        {missing ? t("нет папки") : `${shortLangCode(lang)}${pct === null ? "" : ` ${pct}%`}`}
      </small>
      {progress && <ProgressBar progress={progress} />}
    </>
  );
}

function ActiveProject() {
  const project = useRetrStore((s) => s.project);
  const sessions = useRetrStore((s) => s.sessions);
  const openProject = useRetrStore((s) => s.openProject);
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);
  const removeRecentProject = useRetrStore((s) => s.removeRecentProject);
  const createSession = useRetrStore((s) => s.createSession);
  const setBatchOpen = useRetrStore((s) => s.setBatchOpen);
  const leaveBible = useRetrStore((s) => s.leaveBible);
  const editor = useRetrStore((s) => s.uiMode === "workbench");
  const [open, setOpen] = useState(true);

  const children = useMemo(() => {
    const map = new Map<number, ChatSessionRow[]>();
    for (const s of sessions) {
      if (s.kind !== "subagent" || s.parent_session_id === null) continue;
      map.set(s.parent_session_id, [...(map.get(s.parent_session_id) ?? []), s]);
    }
    return map;
  }, [sessions]);

  if (!project) return null;
  const main = sessions.filter((s) => s.kind === "main");
  const langs = project.available_langs.filter(
    (l) => l.toLowerCase() !== project.target_lang.toLowerCase(),
  );

  return (
    <section className="project-open" data-testid={`sidebar-project-${project.name}`}>
      <div className="project-row">
        <button
          type="button"
          className="project-head"
          title={project.game_root}
          aria-label={project.name}
          aria-expanded={open}
          onClick={() => setOpen((v) => !v)}
        >
          <ProjectTitle
            name={project.name}
            lang={project.target_lang}
            progress={project.overview.progress}
          />
        </button>
        <ActionMenu
          label={t("Действия: {name}", { name: project.name })}
          testId="project-menu-btn"
          items={[
            ...langs.map((lang) => ({
              id: `lang-${lang}`,
              label: t("Перейти на язык {lang}", { lang }),
              run: () => void openProject(project.game_root, lang),
            })),
            {
              id: "folder",
              label: t("Открыть папку"),
              separated: langs.length > 0,
              run: () => void openInExplorer(project.game_root),
            },
            { id: "refresh", label: t("Обновить из игры"), run: () => void refreshFromGame() },
            {
              id: "remove",
              label: t("Убрать из списка"),
              separated: true,
              run: () => void removeRecentProject(project.game_root),
            },
          ]}
        />
      </div>
      {open && editor && <ProjectFiles />}
      {open && !editor && (
        <div role="group" aria-label={t("Чаты {name}", { name: project.name })}>
          {main.map((s) => (
            <div key={s.id}>
              <ChatItem session={s} canDelete={main.length > 1} />
              {(children.get(s.id) ?? []).map((ch) => (
                <SubagentItem key={ch.id} session={ch} />
              ))}
            </div>
          ))}
          <button
            type="button"
            className="chat-item"
            onClick={async () => {
              if (!(await leaveBible())) return;
              setBatchOpen(false);
              await createSession();
            }}
            data-testid="new-session-btn"
          >
            <IconPlus size={11} />
            <span>{t("Новый чат")}</span>
          </button>
        </div>
      )}
    </section>
  );
}

/** В «Редакторе» на месте чатов стоят файлы проекта. */
function ProjectFiles() {
  const files = useRetrStore((s) => s.project?.files ?? []);
  const selected = useRetrStore((s) => s.selectedFileId);
  const elsewhere = useRetrStore((s) => s.searchQuery.trim() !== "" || s.bibleDrawerOpen);
  const selectFile = useRetrStore((s) => s.selectFile);
  return (
    <div role="group" aria-label={t("Файлы проекта")}>
      <button
        type="button"
        className="chat-item is-all"
        aria-current={(selected === null && !elsewhere) || undefined}
        onClick={() => void selectFile(null, undefined)}
        data-testid="wb-file-all"
      >
        <span>{t("Весь проект")}</span>
      </button>
      {files.map((f) => (
        <button
          key={f.id}
          type="button"
          className="file-item"
          aria-current={(selected === f.id && !elsewhere) || undefined}
          title={
            f.dirty_export
              ? t("{rel_tl_path}, ещё не записан в игру", { rel_tl_path: f.rel_tl_path })
              : f.rel_tl_path
          }
          onClick={() => void selectFile(f.id, undefined)}
          data-testid={`wb-file-${f.id}`}
        >
          <span>{f.rel_tl_path}</span>
          <small>{percent(f.progress) ?? 100}%</small>
          <ProgressBar progress={f.progress} />
        </button>
      ))}
    </div>
  );
}

function useChatState(session: ChatSessionRow) {
  const selected = useRetrStore(
    (s) => !s.batchOpen && !s.bibleDrawerOpen && s.activeSessionId === session.id,
  );
  const running = useRetrStore(
    (s) => session.status === "running" || Boolean(s.streamingBySession[session.id]),
  );
  return { selected, running };
}

function ChatMark({ running }: { running: boolean }) {
  return running ? (
    <i className="state-mark is-running" role="img" aria-label={t("Работает")} />
  ) : (
    <i className="state-mark" />
  );
}

function ChatItem({ session, canDelete }: { session: ChatSessionRow; canDelete: boolean }) {
  const selectSession = useRetrStore((s) => s.selectSession);
  const renameSession = useRetrStore((s) => s.renameSession);
  const deleteSession = useRetrStore((s) => s.deleteSession);
  const { selected, running } = useChatState(session);
  const [draft, setDraft] = useState<string | null>(null);

  const commit = () => {
    const title = draft?.trim();
    setDraft(null);
    if (title && title !== chatTitle(session.title)) void renameSession(session.id, title);
  };

  if (draft !== null) {
    return (
      <div className="chat-item">
        <ChatMark running={running} />
        <input
          autoFocus
          aria-label={t("Название чата")}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onFocus={(e) => e.target.select()}
          onBlur={commit}
          onKeyDown={(e) => {
            if (e.key === "Enter") commit();
            if (e.key === "Escape") setDraft(null);
          }}
          data-testid={`rename-session-input-${session.id}`}
        />
      </div>
    );
  }

  return (
    <div className="chat-row">
      <button
        type="button"
        className="chat-item"
        aria-current={selected || undefined}
        title={chatTitle(session.title)}
        onClick={() => void selectSession(session.id)}
        onDoubleClick={() => setDraft(chatTitle(session.title))}
        data-testid={`sidebar-session-${session.id}`}
      >
        <ChatMark running={running} />
        <span key={session.title}>{chatTitle(session.title)}</span>
      </button>
      <ActionMenu
        label={t("Действия с чатом {title}", { title: chatTitle(session.title) })}
        testId={`session-menu-${session.id}`}
        items={[
          {
            id: "rename",
            label: t("Переименовать"),
            run: () => setDraft(chatTitle(session.title)),
          },
          ...(canDelete
            ? [
                {
                  id: "delete",
                  label: t("Удалить чат"),
                  danger: true,
                  run: () => void deleteSession(session.id),
                },
              ]
            : []),
        ]}
      />
    </div>
  );
}

function SubagentItem({ session }: { session: ChatSessionRow }) {
  const selectSession = useRetrStore((s) => s.selectSession);
  const { selected, running } = useChatState(session);
  return (
    <button
      type="button"
      className="chat-item is-child"
      aria-current={selected || undefined}
      title={chatTitle(session.title)}
      onClick={() => void selectSession(session.id)}
      data-testid={`sidebar-subagent-${session.id}`}
    >
      <ChatMark running={running} />
      <span>{chatTitle(session.title)}</span>
    </button>
  );
}

function BatchLine() {
  const jobs = useRetrStore((s) => s.batchJobs);
  const open = useRetrStore((s) => s.batchOpen && !s.bibleDrawerOpen);
  const setOpen = useRetrStore((s) => s.setBatchOpen);
  const left = useRetrStore((s) => s.project?.overview.progress.untranslated ?? 0);
  const job = jobs.find(isActiveBatch);
  const pct = job && job.total_chunks > 0 ? (job.done_chunks / job.total_chunks) * 100 : 0;
  return (
    <button
      type="button"
      className="batch-line"
      aria-current={open || undefined}
      onClick={() => setOpen(true)}
      data-testid="batch-menu-btn"
    >
      <span>{t("Пакетный перевод")}</span>
      <small>
        {job
          ? job.status === "running"
            ? `${Math.floor(pct)}%`
            : t("пауза")
          : left > 0
            ? t("ещё {left}", { left })
            : ""}
      </small>
      {job && (
        <span className="workbar">
          <i
            className={job.status === "running" ? "is-running" : "is-paused"}
            style={{ width: `${pct}%` }}
          />
        </span>
      )}
    </button>
  );
}
