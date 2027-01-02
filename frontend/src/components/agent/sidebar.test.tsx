import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatSessionRow, DetectedLanguages, RetrProjectState } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { ConfirmDialog } from "../common/ConfirmDialog";
import { HomeStart } from "../home/HomeStart";
import { AgentView } from "./AgentView";
import { ProjectsSidebar } from "./ProjectsSidebar";

const mocks = vi.hoisted(() => ({
  retrListMessages: vi.fn(),
  retrFinishSession: vi.fn(),
  retrDeleteSession: vi.fn(),
  retrCreateSession: vi.fn(),
  retrLanguageProgress: vi.fn(),
  retrDetectLanguages: vi.fn(),
  retrSetSourceLang: vi.fn(),
  retrPrepareProject: vi.fn(),
  retrOpenProject: vi.fn(),
  retrAgentSend: vi.fn(),
}));

vi.mock("../../api/ipc", async (original) => {
  const real = await original<typeof import("../../api/ipc")>();
  const api = new Proxy(mocks as Record<string, unknown>, {
    get: (known, name: string) => known[name] ?? vi.fn().mockResolvedValue(null),
  });
  return { ...real, api };
});

const progress = { staged: 0, untranslated: 5, draft: 5, approved: 0 };
const project = {
  game_root: "C:/g",
  name: "Demo",
  target_lang: "russian",
  available_langs: ["french", "russian"],
  overview: { progress, source_lang: "", pending_staged_count: 0, dirty_files_count: 0 },
  files: [],
  checkpoints: [],
  external_modified: [],
} as unknown as RetrProjectState;
const detected: DetectedLanguages = {
  game_root: "C:/g",
  name: "Demo",
  has_game_dir: true,
  has_db: false,
  languages: ["french"],
  recommended_lang: "french",
};

let chats: ChatSessionRow[];
const chat = (id: number, title: string, more: object = {}) =>
  ({
    id,
    title,
    kind: "main",
    parent_session_id: null,
    status: "idle",
    updated_at: 1,
    ...more,
  }) as ChatSessionRow;
const store = () => useRetrStore.getState();
const row = (id: number) => screen.queryByTestId(`sidebar-session-${id}`);

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  chats = [
    chat(1, "Первый"),
    chat(2, "Второй"),
    chat(3, "Помощник", { kind: "subagent", parent_session_id: 1 }),
  ];
  mocks.retrListMessages.mockResolvedValue([{}, {}]);
  mocks.retrFinishSession.mockImplementation(async (id: number, done: boolean) => {
    const found = store().sessions.find((s) => s.id === id)!;
    return { ...found, finished_at: done ? 5 : null };
  });
  mocks.retrDeleteSession.mockResolvedValue(true);
  mocks.retrCreateSession.mockImplementation(async (title: string) => chat(9, title));
  mocks.retrLanguageProgress.mockResolvedValue([
    { lang: "french", progress: { staged: 0, untranslated: 0, draft: 0, approved: 4 } },
  ]);
  mocks.retrDetectLanguages.mockResolvedValue(detected);
  useUiStore.setState({ toasts: [], confirmState: null });
  useRetrStore.setState({
    project,
    recentProjects: [],
    sessions: chats,
    activeSessionId: 1,
    messages: [],
    messagesSessionId: 1,
    messagesLoading: false,
    streamingBySession: {},
    preparePrompt: null,
    preparing: null,
    uiMode: "agent",
    batchOpen: false,
    bibleDrawerOpen: false,
    sidebarCollapsed: false,
    activeHarnessId: null,
    endpoints: [],
  });
});

describe("finishing and deleting chats", () => {
  it("hides a finished chat with its subagents and brings it back", async () => {
    render(<ProjectsSidebar />);
    expect(screen.queryByTestId("finished-toggle")).toBeNull();
    fireEvent.click(screen.getByTestId("session-finish-1"));
    await waitFor(() => expect(row(1)).toBeNull());
    expect(screen.queryByTestId("sidebar-subagent-3")).toBeNull();
    await waitFor(() => expect(store().activeSessionId).toBe(2));

    fireEvent.click(screen.getByTestId("finished-toggle"));
    expect(row(1)?.parentElement).toHaveClass("is-done");
    fireEvent.click(screen.getByTestId("session-resume-1"));
    await waitFor(() => expect(row(1)?.parentElement).not.toHaveClass("is-done"));
    expect(mocks.retrFinishSession).toHaveBeenLastCalledWith(1, false);
  });

  it("undoes finishing from the message and returns to the chat", async () => {
    render(<ProjectsSidebar />);
    fireEvent.click(screen.getByTestId("session-finish-1"));
    await waitFor(() => expect(store().activeSessionId).toBe(2));
    act(() => useUiStore.getState().toasts[0].action?.run());
    await waitFor(() => expect(store().activeSessionId).toBe(1));
    expect(store().sessions.find((s) => s.id === 1)?.finished_at).toBeNull();
  });

  it("opens an empty chat after the last one is finished", async () => {
    useRetrStore.setState({ sessions: [chats[0]] });
    render(<ProjectsSidebar />);
    fireEvent.click(screen.getByTestId("session-finish-1"));
    await waitFor(() => expect(store().activeSessionId).toBe(9));
  });

  it("cannot finish a chat while its agent works", () => {
    useRetrStore.setState({ sessions: [chat(1, "Первый", { status: "running" })] });
    render(<ProjectsSidebar />);
    expect(screen.getByTestId("session-finish-1")).toBeDisabled();
  });

  it("deletes only after a confirmation that also offers to finish", async () => {
    render(
      <>
        <ProjectsSidebar />
        <ConfirmDialog />
      </>,
    );
    fireEvent.click(screen.getByTestId("session-delete-2"));
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("Удалить «Второй»?");
    expect(dialog).toHaveTextContent("Сообщений2");
    expect(within(dialog).getByRole("button", { name: "Завершить" })).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Отмена" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(mocks.retrDeleteSession).not.toHaveBeenCalled();

    fireEvent.click(screen.getByTestId("session-delete-2"));
    fireEvent.click(
      within(await screen.findByRole("dialog")).getByRole("button", { name: "Удалить" }),
    );
    await waitFor(() => expect(row(2)).toBeNull());
    expect(mocks.retrDeleteSession).toHaveBeenCalledWith(2);
  });

  it("shows a finished chat for reading until it is resumed", async () => {
    useRetrStore.setState({ sessions: [chat(1, "Первый", { finished_at: 5 })] });
    render(<AgentView />);
    expect(screen.queryByTestId("agent-composer-input")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Возобновить" }));
    expect(await screen.findByTestId("agent-composer-input")).toBeInTheDocument();
  });
});

describe("project languages", () => {
  const openMenu = () => fireEvent.click(screen.getByTestId("project-lang"));

  it("lists translations with their progress and changes the original language", async () => {
    render(<ProjectsSidebar />);
    expect(screen.getByTestId("project-lang")).toHaveTextContent("Русский50%");
    openMenu();
    await waitFor(() =>
      expect(screen.getByTestId("project-lang-french")).toHaveTextContent("Французский100%"),
    );
    expect(screen.getByTestId("project-lang-source")).toHaveTextContent("Определит модель");
    fireEvent.click(screen.getByTestId("project-lang-source"));
    fireEvent.click(screen.getByTestId("lang-ja"));
    await waitFor(() => expect(store().project?.overview.source_lang).toBe("ja"));
    expect(mocks.retrSetSourceLang).toHaveBeenCalledWith("C:/g", "ja");
  });

  it("adds a language from the project menu", async () => {
    mocks.retrDetectLanguages.mockResolvedValue({
      ...detected,
      has_db: true,
      languages: ["french", "russian"],
      source_lang: "ja",
    });
    const view = render(<ProjectsSidebar />);
    openMenu();
    fireEvent.click(screen.getByTestId("project-lang-add"));
    await waitFor(() => expect(store().preparePrompt?.adding).toBe(true));
    view.unmount();

    render(<HomeStart dragging={false} onConnectApi={vi.fn()} onConnectCli={vi.fn()} />);
    const form = screen.getByTestId("prepare-prompt");
    expect(form).toHaveTextContent("Новый язык для Demo");
    expect(screen.getByTestId("prepare-source")).toHaveTextContent("Японский");
    expect(within(form).getByRole("button", { name: "Добавить" })).toBeDisabled();
    fireEvent.click(screen.getByTestId("prepare-target"));
    const search = screen.getByTestId("lang-search");
    fireEvent.change(search, { target: { value: "pt-BR" } });
    expect(form).toHaveTextContent("Ren’Py не примет такое имя папки");
    fireEvent.change(search, { target: { value: "pirate" } });
    fireEvent.keyDown(search, { key: "Enter" });
    fireEvent.submit(form);
    await waitFor(() =>
      expect(mocks.retrPrepareProject).toHaveBeenCalledWith("C:/g", "pirate", false),
    );
    expect(mocks.retrSetSourceLang).not.toHaveBeenCalled();
  });

  it("asks when a game is translated only into other languages", async () => {
    await act(() => store().inspectFolderForOpen("C:/g"));
    expect(mocks.retrOpenProject).not.toHaveBeenCalled();
    render(<HomeStart dragging={false} onConnectApi={vi.fn()} onConnectCli={vi.fn()} />);
    expect(screen.getByTestId("prepare-target")).toHaveTextContent("Русский");
    fireEvent.click(screen.getByTestId("found-lang-french"));
    await waitFor(() => expect(mocks.retrOpenProject).toHaveBeenCalledWith("C:/g", "french"));
  });

  it("opens a translation into the user's language whatever its folder is called", async () => {
    mocks.retrDetectLanguages.mockResolvedValue({ ...detected, languages: ["french", "ru"] });
    await act(() => store().inspectFolderForOpen("C:/other"));
    expect(mocks.retrOpenProject).toHaveBeenCalledWith("C:/other", "ru");
  });
});
