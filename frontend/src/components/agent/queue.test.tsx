import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatMessageRow, ChatSessionRow, RetrProjectState } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { AgentComposer } from "./AgentComposer";
import { ChatFeed, useChat } from "./ChatFeed";

const mocks = vi.hoisted(() => ({
  retrAgentQueue: vi.fn(),
  retrAgentUnqueue: vi.fn(),
  retrAgentSend: vi.fn(),
  retrListSessions: vi.fn(),
  retrListMessages: vi.fn(),
}));

vi.mock("../../api/ipc", async (original) => {
  const real = await original<typeof import("../../api/ipc")>();
  const api = new Proxy(mocks as Record<string, unknown>, {
    get: (known, name: string) => known[name] ?? vi.fn().mockResolvedValue(null),
  });
  return { ...real, api };
});

const message = (id: number, role: string, content: string, log?: object): ChatMessageRow => ({
  id,
  session_id: 7,
  run_id: 1,
  role,
  content,
  tool_calls_json: log ? JSON.stringify(log) : null,
  attachments_json: null,
  created_at: 0,
});

const step = { type: "tool", id: "t", name: "get_bible", ok: true, summary: "ok" };
const firstPart = { version: 2, duration_ms: 9000, model: "m", continues: true, blocks: [step] };
const session = { id: 7, title: "Чат", kind: "main", status: "running" } as ChatSessionRow;
const store = () => useRetrStore.getState();

function Chat() {
  const chat = useChat();
  return (
    <>
      <ChatFeed chat={chat} testId="feed" />
      <AgentComposer canRetry={chat.canRetry} />
    </>
  );
}

const write = (text: string) => {
  const field = screen.getByTestId("agent-composer-input");
  fireEvent.change(field, { target: { value: text } });
  fireEvent.keyDown(field, { key: "Enter" });
};

beforeEach(() => {
  for (const mock of Object.values(mocks)) mock.mockReset();
  mocks.retrAgentQueue.mockResolvedValue("step");
  mocks.retrAgentUnqueue.mockResolvedValue(true);
  mocks.retrAgentSend.mockResolvedValue(undefined);
  mocks.retrListSessions.mockResolvedValue([session]);
  mocks.retrListMessages.mockResolvedValue([message(1, "user", "Задание")]);
  useRetrStore.setState({
    project: {
      game_root: "C:/g",
      target_lang: "russian",
      files: [],
    } as unknown as RetrProjectState,
    sessions: [session],
    activeSessionId: 7,
    messages: [message(1, "user", "Задание")],
    messagesSessionId: 7,
    messagesLoading: false,
    streamingBySession: { 7: { text: "", tools: [], blocks: [] } },
    queuedBySession: {},
    lastErrorBySession: {},
    composerDrafts: {},
    endpoints: [
      { id: "e", name: "E", protocol: "open_ai_compat", default_model: "m", base_url: "http://x" },
    ] as never,
    activeHarnessId: null,
  });
});

describe("messages sent while the agent works", () => {
  it("waits above the input and moves between the two parts of the log once read", async () => {
    render(<Chat />);
    write("Уточнение");
    expect((await screen.findByTestId("agent-queued")).textContent).toContain("на следующем шаге");
    expect(mocks.retrAgentSend).not.toHaveBeenCalled();
    const id = store().queuedBySession[7][0].id;
    expect(mocks.retrAgentQueue).toHaveBeenCalledWith(7, id, "Уточнение", []);

    act(() =>
      store().handleAgentEvent({
        type: "messages_read",
        session_id: 7,
        ids: [id],
        messages: [message(2, "assistant", "", firstPart), message(3, "user", "Уточнение")],
      }),
    );
    expect(screen.queryByTestId("agent-queued")).toBeNull();
    expect(screen.getByText("Уточнение").closest(".user-msg")?.className).toContain("is-inserted");
    expect(screen.getByText("Задание").closest(".user-msg")?.className).not.toContain(
      "is-inserted",
    );
    expect(screen.getByText("Думаю")).toBeTruthy();
  });

  it("gives the text back unless the agent already has it", async () => {
    render(<Chat />);
    write("Передумал");
    await waitFor(() => expect(store().queuedBySession[7][0].delivery).toBe("step"));

    mocks.retrAgentUnqueue.mockResolvedValueOnce(false);
    fireEvent.click(screen.getByLabelText("Не отправлять"));
    await waitFor(() => expect(mocks.retrAgentUnqueue).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId("agent-queued")).toBeTruthy();

    fireEvent.click(screen.getByLabelText("Не отправлять"));
    await waitFor(() => expect(screen.queryByTestId("agent-queued")).toBeNull());
    expect(screen.getByTestId<HTMLTextAreaElement>("agent-composer-input").value).toBe("Передумал");
  });

  it("starts the next turn when the agent finishes without reading", async () => {
    mocks.retrAgentQueue.mockResolvedValue("turn");
    render(<Chat />);
    write("Первое");
    write("Второе");
    await waitFor(() => expect(store().queuedBySession[7].every((m) => m.delivery)).toBe(true));
    expect(screen.getByTestId("agent-queue").textContent).toContain("когда закончит отвечать");

    const done = [message(1, "user", "Задание"), message(2, "assistant", "Готово")];
    mocks.retrListMessages.mockResolvedValue(done);
    act(() =>
      store().handleAgentEvent({ type: "done", session_id: 7, run_id: 1, final_text: "Готово" }),
    );
    expect(screen.queryByTestId("agent-queue")).toBeNull();
    await waitFor(() => expect(mocks.retrAgentSend).toHaveBeenCalledTimes(1));
    expect(mocks.retrAgentSend.mock.calls[0].slice(0, 2)).toEqual([7, "Первое\n\nВторое"]);
    // Список, прочитанный раньше записи в базу, не прячет отправленное.
    await act(() => store().loadSessions());
    expect(store().messages.map((m) => m.content)).toEqual([
      "Задание",
      "Готово",
      "Первое\n\nВторое",
    ]);
  });

  it("keeps the message after Stop and sends it together with the next one", async () => {
    render(<Chat />);
    write("Осталось");
    await waitFor(() => expect(store().queuedBySession[7][0].delivery).toBe("step"));
    await act(() => store().cancelAgentTurn(7));
    expect(screen.getByTestId("agent-queued").textContent).toContain("Агент остановлен");

    write("Ещё");
    await waitFor(() => expect(mocks.retrAgentSend).toHaveBeenCalledTimes(1));
    expect(mocks.retrAgentSend.mock.calls[0][1]).toBe("Осталось\n\nЕщё");
    expect(screen.queryByTestId("agent-queued")).toBeNull();
  });

  it("sends at once when the turn ended while the message was on its way", async () => {
    let answer: (v: null) => void = () => {};
    mocks.retrAgentQueue.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    render(<Chat />);
    write("Впритык");
    act(() => useRetrStore.setState({ streamingBySession: {} }));
    await act(async () => answer(null));
    await waitFor(() => expect(mocks.retrAgentSend).toHaveBeenCalledTimes(1));
  });
});
