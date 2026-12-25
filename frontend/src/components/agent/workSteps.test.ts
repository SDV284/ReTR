import { describe, expect, it } from "vitest";
import { runTotals, stepResult, stepTitle } from "./workSteps";

describe("work steps", () => {
  it("turns tool names and raw summaries into plain words", () => {
    const read = { name: "read_scene", ok: true, summary: "прочитано 14 строк" };
    expect(stepTitle(read)).toBe("Прочитал реплики");
    expect(stepResult(read)).toBe("14 реплик");
    expect(stepResult({ name: "stage_edits", ok: true, summary: "+3 staged (QA err: 1)" })).toBe(
      "3 реплики, с ошибками: 1",
    );
    expect(stepResult({ name: "run_qa", ok: true, summary: "находок QA: 0" })).toBe(
      "замечаний нет",
    );
    expect(stepTitle({ name: "read_scene" }, true)).toBe("Читаю реплики");
    expect(stepTitle({ name: "Bash", ok: true })).toBe("Bash");
  });

  it("hides raw answers of external programs but keeps the reason of a failure", () => {
    const json = '{"count": 14, "entries": [{"id": 1}]}';
    expect(stepResult({ name: "read_scene", ok: true, summary: json })).toBe("14 реплик");
    expect(stepResult({ name: "get_bible", ok: true, summary: json })).toBe("");
    expect(stepResult({ name: "stage_edits", ok: true, summary: "ok" })).toBe("");
    expect(stepResult({ name: "stage_edits", ok: false, summary: "реплика 8 изменилась" })).toBe(
      "реплика 8 изменилась",
    );
    expect(stepResult({ name: "read_scene", ok: true, summary: "выполняется…" })).toBe(
      "не закончено",
    );
  });

  it("sums up a run", () => {
    expect(
      runTotals([
        { name: "read_scene", ok: true, summary: "прочитано 14 строк" },
        { name: "stage_edits", ok: true, summary: "+3 staged (QA err: 0)" },
        { name: "stage_edits", ok: false, summary: "конфликт" },
      ]),
    ).toEqual({ text: "прочитал 14 реплик, предложил 3", failed: 1 });
    expect(runTotals([{ name: "get_bible", ok: true, summary: "ok" }]).text).toBe("1 шаг");
  });
});
