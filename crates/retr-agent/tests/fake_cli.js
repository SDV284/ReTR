#!/usr/bin/env node
// Поддельные Claude Code, Codex и agy для tests/cli_chat.rs. Поведение задаёт mode.txt рядом,
// аргументы и запрос каждого запуска записываются в calls.jsonl.
const fs = require("fs");
const path = require("path");

const args = process.argv.slice(2);
if (args[0] === "acp") return acp();
if (args.includes("app-server")) return appServer();
const mode = fs.readFileSync(path.join(__dirname, "mode.txt"), "utf8").trim();
const flag = args.indexOf("--resume");
const resumed = flag >= 0 ? args[flag + 1] : null;
function out(event) {
  fs.writeSync(1, JSON.stringify(event) + "\n");
}

// Сообщения приходят по одному на строку, ввод при этом остаётся открытым.
let input = "";
const readLine = () => {
  const buf = Buffer.alloc(65536);
  while (!input.includes("\n")) {
    const n = fs.readSync(0, buf, 0, buf.length, null);
    if (!n) return null;
    input += buf.toString("latin1", 0, n);
  }
  const at = input.indexOf("\n");
  const line = Buffer.from(input.slice(0, at), "latin1").toString("utf8");
  input = input.slice(at + 1);
  return JSON.parse(line).message.content[0].text;
};
const prompt = readLine();
const runs = record(resumed, prompt);

if (mode === "lost" && resumed) {
  const errors = ["No conversation found with session ID: " + resumed];
  out({ type: "result", is_error: true, session_id: resumed, errors });
  process.exit(1);
} else {
  const id = resumed || "claude-" + runs;
  out({ type: "system", subtype: "init", session_id: id });
  if (mode === "fail") {
    out({ type: "result", is_error: true, result: "boom" });
    process.exit(1);
  }
  const say = (text) => {
    const delta = { type: "text_delta", text };
    out({ type: "stream_event", session_id: id, event: { type: "content_block_delta", delta } });
  };
  say("answer-" + runs);
  if (mode === "step") {
    // Шаг с инструментом ReTR: к его ответу сообщение пользователя должно уже лежать в stdin.
    const config = JSON.parse(fs.readFileSync(args[args.indexOf("--mcp-config") + 1], "utf8"));
    const { url, headers } = config.mcpServers.retr;
    const block = { type: "tool_use", id: "t1", name: "mcp__retr__project_overview", input: {} };
    out({ type: "assistant", message: { content: [block] } });
    callRetr(url, headers).then(() => {
      const read = readLine();
      out({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1" }] } });
      say("read: " + read);
      out({ type: "result", is_error: false, session_id: id });
    });
  } else if (mode === "hang") {
    setTimeout(() => {}, 60000);
  } else if (mode === "crash") {
    process.exit(3);
  } else {
    out({ type: "result", is_error: false, session_id: id });
  }
}

/** Записывает запуск и возвращает его номер. */
function record(resumed, prompt) {
  const calls = path.join(__dirname, "calls.jsonl");
  fs.appendFileSync(calls, JSON.stringify({ resumed, prompt }) + "\n");
  return fs.readFileSync(calls, "utf8").trim().split("\n").length;
}

async function callRetr(url, headers) {
  const params = { name: "project_overview", arguments: {} };
  const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params });
  await (await fetch(url, { method: "POST", headers, body })).text();
}

function onMessages(handle) {
  require("readline")
    .createInterface({ input: process.stdin })
    .on("line", (line) => handle(JSON.parse(line)));
}

// Порядок событий записан с настоящего `codex app-server` 0.179.0.
function appServer() {
  const mode = fs.readFileSync(path.join(__dirname, "mode.txt"), "utf8").trim();
  const send = (msg) => out({ jsonrpc: "2.0", ...msg });
  let thread;
  let resumed = null;
  let retr;
  const read = [];
  const event = (method, params) => send({ method, params: { threadId: thread, turnId: "turn-1", ...params } });
  const say = (itemId, delta) => event("item/agentMessage/delta", { itemId, delta });
  const end = (status, error = null) =>
    send({ method: "turn/completed", params: { threadId: thread, turn: { id: "turn-1", status, error } } });
  const run = (prompt) => {
    const runs = record(resumed, prompt);
    if (mode === "fail") return end("failed", { message: "boom" });
    say("m1", "answer-" + runs);
    if (mode === "crash") process.exit(3);
    if (mode === "ok" || mode === "lost") return end("completed");
    if (mode !== "step") return;
    const item = { type: "mcpToolCall", id: "c1", server: "retr", tool: "project_overview", arguments: {}, error: null };
    event("item/started", { item: { ...item, status: "inProgress" } });
    callRetr(retr.url, retr.http_headers).then(() => {
      event("item/completed", { item: { ...item, status: "completed" } });
      for (const m of read) event("item/started", { item: { type: "userMessage", id: "u", clientId: m.id } });
      say("m2", "read: " + read.map((m) => m.text).join("|"));
      end("completed");
    });
  };
  onMessages(({ id, method, params }) => {
    if (method === "initialize") return send({ id, result: {} });
    if (method === "initialized") return;
    if (method === "model/list") {
      if (mode !== "models") process.exit(3);
      return send({ id, result: { data: [{ id: "gpt-new", displayName: "GPT New" }], nextCursor: null } });
    }
    if (method === "thread/resume" && mode === "lost") {
      return send({ id, error: { code: -32600, message: "no rollout found for thread id " + params.threadId } });
    }
    if (method === "thread/resume" || method === "thread/start") {
      retr = params.config["mcp_servers.retr"];
      resumed = params.threadId || null;
      const runs = path.join(__dirname, "calls.jsonl");
      const next = fs.existsSync(runs) ? fs.readFileSync(runs, "utf8").trim().split("\n").length + 1 : 1;
      thread = resumed || "codex-" + next;
      return send({ id, result: { thread: { id: thread } } });
    }
    if (method === "turn/start") {
      send({ id, result: { turn: { id: "turn-1" } } });
      return run(params.input[0].text);
    }
    if (method === "turn/steer") {
      read.push({ id: params.clientUserMessageId, text: params.input[0].text });
      return send({ id, result: { turnId: "turn-1" } });
    }
    if (method === "turn/interrupt") {
      send({ id, result: {} });
      end("interrupted");
    }
  });
}

// Порядок сообщений записан с настоящего `agy acp` 1.6.2: на второй session/prompt он сразу
// закрывает первый, а начатый шаг и ход продолжает под вторым.
function acp() {
  const refuse = fs.readFileSync(path.join(__dirname, "mode.txt"), "utf8").trim() === "refuse";
  const send = (msg) => out({ jsonrpc: "2.0", ...msg });
  const update = (u) => send({ method: "session/update", params: { sessionId: "agy-1", update: u } });
  const call = { toolCallId: "t1", name: "call_mcp_tool", rawInput: { ServerName: "retr", ToolName: "project_overview", Arguments: {} } };
  let mcp;
  let open;
  const read = [];
  const onMessage = ({ id, method, params }) => {
    if (method === "initialize") return send({ id, result: { protocolVersion: 1 } });
    if (method === "session/new") {
      mcp = params.mcpServers[0];
      return send({ id, result: { sessionId: "agy-1" } });
    }
    const text = params.prompt[0].text;
    if (open !== undefined) {
      if (refuse) return send({ id, error: { code: -32600, message: "prompt in progress" } });
      send({ id: open, result: { stopReason: "end_turn" } });
      open = id;
      return read.push(text);
    }
    open = id;
    update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: "answer-1" } });
    update({ sessionUpdate: "tool_call", status: "in_progress", ...call });
    const headers = Object.fromEntries(mcp.headers.map((h) => [h.name, h.value]));
    callRetr(mcp.url, headers).then(() => {
      update({ sessionUpdate: "tool_call_update", status: "completed", ...call });
      const answer = "read: " + read.join("|");
      update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: answer } });
      send({ id: open, result: { stopReason: "end_turn" } });
    });
  };
  onMessages(onMessage);
}
