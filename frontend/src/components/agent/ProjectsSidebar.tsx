import { type ReactNode, useMemo, useState } from "react";
import { t } from "../../i18n";
import { pickProjectFolder } from "../../api/dialogs";
import { api } from "../../api/ipc";
import type {
  BatchJobSummary,
  ChatSessionRow,
  LanguageProgress,
  LineProgress,
  RecentProjectSummary,
  RetrProjectState,
} from "../../api/types";
import { chatTitle, useRetrStore } from "../../store/retr";
import { formatWhen, shortLangCode } from "../../utils/format";
import { folderTitle } from "../../utils/languages";
import {
  IconCheck,
  IconChevronDown,
  IconFolder,
  IconPencil,
  IconPlus,
  IconResume,
  IconTrash,
} from "../common/Icons";
import { LanguageList, sourceTitle } from "../common/LanguagePicker";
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
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);
  const removeRecentProject = useRetrStore((s) => s.removeRecentProject);
  const createSession = useRetrStore((s) => s.createSession);
  const setBatchOpen = useRetrStore((s) => s.setBatchOpen);
  const leaveBible = useRetrStore((s) => s.leaveBible);
  const editor = useRetrStore((s) => s.uiMode === "workbench");
  const [open, setOpen] = useState(true);
  const [showFinished, setShowFinished] = useState(false);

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
  const current = main.filter((s) => !s.finished_at);
  const finished = main.filter((s) => s.finished_at);
  const chat = (s: ChatSessionRow) => (
    <div key={s.id}>
      <ChatItem session={s} />
      {(children.get(s.id) ?? []).map((ch) => (
        <SubagentItem key={ch.id} session={ch} />
      ))}
    </div>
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
          <strong>{project.name}</strong>
        </button>
        <ActionMenu
          label={t("Действия: {name}", { name: project.name })}
          testId="project-menu-btn"
          items={[
            {
              id: "folder",
              label: t("Открыть папку"),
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
      <ProjectLanguage project={project} />
      {open && editor && <ProjectFiles />}
      {open && !editor && (
        <div role="group" aria-label={t("Чаты {name}", { name: project.name })}>
          {current.map(chat)}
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
          {finished.length > 0 && (
            <button
              type="button"
              className="done-toggle"
              aria-expanded={showFinished}
              title={showFinished ? t("Скрыть завершённые") : t("Показать завершённые")}
              onClick={() => setShowFinished((v) => !v)}
              data-testid="finished-toggle"
            >
              <IconChevronDown size={11} />
              {t("Завершённые")}
              <small>{finished.length}</small>
            </button>
          )}
          {showFinished && finished.map(chat)}
        </div>
      )}
    </section>
  );
}

/** Язык перевода: меню со всеми переводами игры, новым языком и языком оригинала. */
function ProjectLanguage({ project }: { project: RetrProjectState }) {
  const openProject = useRetrStore((s) => s.openProject);
  const addLanguage = useRetrStore((s) => s.addLanguage);
  const setSourceLang = useRetrStore((s) => s.setSourceLang);
  const [known, setKnown] = useState<LanguageProgress[]>([]);
  const [pickSource, setPickSource] = useState(false);
  const { game_root, target_lang, overview } = project;
  const own = percent(overview.progress);
  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();
  // Папки текущего языка ещё может не быть на диске, но в меню он нужен.
  const langs = project.available_langs.some((l) => same(l, target_lang))
    ? project.available_langs
    : [target_lang, ...project.available_langs];
  const ready = (lang: string) =>
    same(lang, target_lang)
      ? own
      : percent(known.find((k) => same(k.lang, lang))?.progress ?? undefined);

  return (
    <div className="project-lang">
      <ActionMenu
        label={t("Языки проекта")}
        testId="project-lang"
        trigger={
          <>
            {folderTitle(target_lang)}
            <IconChevronDown size={12} />
            {own !== null && <small>{own}%</small>}
          </>
        }
        onOpen={() => {
          setPickSource(false);
          api.retrLanguageProgress(game_root).then(setKnown, () => setKnown([]));
        }}
        items={[
          ...langs.map((lang) => {
            const pct = ready(lang);
            return {
              id: lang,
              label: folderTitle(lang),
              icon: <i className={`state-mark ${same(lang, target_lang) ? "is-approved" : ""}`} />,
              note: pct === null ? undefined : `${pct}%`,
              run: () => {
                if (!same(lang, target_lang)) void openProject(game_root, lang);
              },
            };
          }),
          {
            id: "add",
            label: t("Добавить язык"),
            separated: true,
            run: () => void addLanguage(),
          },
          {
            id: "source",
            label: t("Оригинал"),
            note: sourceTitle(overview.source_lang),
            run: () => setPickSource(true),
          },
        ]}
      />
      <ProgressBar progress={overview.progress} />
      {pickSource && (
        <LanguageList
          kind="source"
          value={overview.source_lang}
          onPick={(code) => {
            setPickSource(false);
            void setSourceLang(code);
          }}
          onClose={() => setPickSource(false)}
        />
      )}
    </div>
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

function ChatItem({ session }: { session: ChatSessionRow }) {
  const selectSession = useRetrStore((s) => s.selectSession);
  const renameSession = useRetrStore((s) => s.renameSession);
  const finishSession = useRetrStore((s) => s.finishSession);
  const resumeSession = useRetrStore((s) => s.resumeSession);
  const askDeleteSession = useRetrStore((s) => s.askDeleteSession);
  const { selected, running } = useChatState(session);
  const [draft, setDraft] = useState<string | null>(null);
  const title = chatTitle(session.title);
  const finished = Boolean(session.finished_at);

  const commit = () => {
    const next = draft?.trim();
    setDraft(null);
    if (next && next !== title) void renameSession(session.id, next);
  };

  const mark = finished ? (
    <span className="done-mark">
      <IconCheck size={13} />
    </span>
  ) : (
    <ChatMark running={running} />
  );

  if (draft !== null) {
    return (
      <div className="chat-row">
        <div className="chat-item">
          {mark}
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
          <small className="is-wide">{t("Enter, чтобы сохранить")}</small>
        </div>
      </div>
    );
  }

  const finishTitle = running
    ? t("Сначала дождитесь агента или остановите его")
    : t("Завершить чат");
  return (
    <div className={`chat-row ${finished ? "is-done" : ""}`}>
      <button
        type="button"
        className="chat-item"
        aria-current={selected || undefined}
        title={title}
        onClick={() => void selectSession(session.id)}
        onDoubleClick={() => setDraft(title)}
        data-testid={`sidebar-session-${session.id}`}
      >
        {mark}
        <span key={session.title}>{title}</span>
        <small className={running ? "is-accent" : ""}>
          {running ? t("работает") : formatWhen(session.updated_at)}
        </small>
      </button>
      <span className="chat-actions">
        <ChatAction
          title={t("Переименовать")}
          of={title}
          testId={`session-rename-${session.id}`}
          run={() => setDraft(title)}
        >
          <IconPencil size={14} />
        </ChatAction>
        {finished ? (
          <ChatAction
            title={t("Возобновить чат")}
            of={title}
            testId={`session-resume-${session.id}`}
            run={async () => {
              if (await resumeSession(session.id)) await selectSession(session.id);
            }}
          >
            <IconResume size={15} />
          </ChatAction>
        ) : (
          <ChatAction
            title={finishTitle}
            of={title}
            disabled={running}
            testId={`session-finish-${session.id}`}
            run={() => void finishSession(session.id)}
          >
            <IconCheck size={14} />
          </ChatAction>
        )}
        <ChatAction
          title={t("Удалить чат")}
          of={title}
          danger
          testId={`session-delete-${session.id}`}
          run={() => void askDeleteSession(session.id)}
        >
          <IconTrash size={14} />
        </ChatAction>
      </span>
    </div>
  );
}

function ChatAction({
  title,
  of,
  danger,
  disabled,
  testId,
  run,
  children,
}: {
  title: string;
  /** Название чата, чтобы в программе чтения кнопки соседних чатов различались. */
  of: string;
  danger?: boolean;
  disabled?: boolean;
  testId: string;
  run: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className={danger ? "is-danger" : undefined}
      title={title}
      aria-label={`${title}: ${of}`}
      disabled={disabled}
      onClick={run}
      data-testid={testId}
    >
      {children}
    </button>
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
