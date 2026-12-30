#!/usr/bin/env node
// Поддельный Claude Code и Codex для tests/cli_chat.rs. Поведение задаёт mode.txt рядом,
// аргументы и запрос каждого запуска записываются в calls.jsonl.
const fs = require("fs");
const path = require("path");

const args = process.argv.slice(2);
const mode = fs.readFileSync(path.join(__dirname, "mode.txt"), "utf8").trim();
const codex = args.includes("exec");
const flag = args.indexOf("--resume");
const resumed = codex
  ? args.includes("resume")
    ? args[args.length - 2]
    : null
  : flag >= 0
    ? args[flag + 1]
    : null;
const out = (event) => fs.writeSync(1, JSON.stringify(event) + "\n");

const prompt = fs.readFileSync(0, "utf8");
const calls = path.join(__dirname, "calls.jsonl");
fs.appendFileSync(calls, JSON.stringify({ codex, resumed, prompt, args }) + "\n");

if (mode === "lost" && resumed) {
  if (codex) {
    fs.writeSync(2, "WARNING: long text\nError: no rollout found for thread id " + resumed + "\n");
  } else {
    const errors = ["No conversation found with session ID: " + resumed];
    out({ type: "result", is_error: true, session_id: resumed, errors });
  }
  process.exit(1);
} else {
  const runs = fs.readFileSync(calls, "utf8").trim().split("\n").length;
  const id = resumed || (codex ? "codex-" : "claude-") + runs;
  if (codex) {
    out({ type: "thread.started", thread_id: id });
  } else {
    out({ type: "system", subtype: "init", session_id: id });
  }
  if (mode === "fail") {
    out(codex ? { type: "turn.failed", error: { message: "boom" } } : { type: "result", is_error: true, result: "boom" });
    process.exit(1);
  }
  const text = "answer-" + runs;
  if (codex) {
    out({ type: "item.completed", item: { type: "agent_message", text } });
  } else {
    const delta = { type: "text_delta", text };
    out({ type: "stream_event", session_id: id, event: { type: "content_block_delta", delta } });
  }
  if (mode === "hang") {
    setTimeout(() => {}, 60000);
  } else if (mode === "crash") {
    process.exit(3);
  } else {
    out(codex ? { type: "turn.completed" } : { type: "result", is_error: false, session_id: id });
  }
}
