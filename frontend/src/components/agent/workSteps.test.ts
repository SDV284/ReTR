import { describe, expect, it } from "vitest";
import { mergeReads, runTotals, stepFacts, stepResult, stepTitle, type ToolStep } from "./workSteps";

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

  it("names the file, the label and the replies of a step", () => {
    const read: ToolStep = {
      name: "read_scene",
      ok: true,
      summary: "ok",
      info: { file: "mod.rpy", file_id: 6, from: 1, to: 80, count: 80, total: 312 },
    };
    expect(stepTitle(read)).toBe("Прочитал mod.rpy");
    expect(stepResult(read)).toBe("реплики 1–80 из 312");
    expect(stepFacts(read)).toContainEqual(["Файл", "mod.rpy"]);
    const label = { ...read, info: { ...read.info, label: "rooftop", to: 14, total: 14 } };
    expect(`${stepTitle(label)}: ${stepResult(label)}`).toBe(
      "Прочитал метку rooftop: 14 реплик, mod.rpy",
    );
    // Пока ответа нет, файл известен из аргументов вызова.
    const files = new Map([[6, "mod.rpy"]]);
    expect(stepTitle({ name: "read_scene", args: { file_id: 6 } }, true, files)).toBe(
      "Читаю mod.rpy",
    );
    expect(
      stepResult({ name: "stage_edits", ok: true, info: { count: 3, file: "a.rpy", stale: 1 } }),
    ).toBe("3 реплики, a.rpy, устарело: 1");
    expect(stepResult({ name: "run_qa", ok: true, info: {} })).toBe("замечаний нет");
    expect(
      stepResult({ name: "get_bible", ok: true, info: { characters: ["Мира"], terms: ["a", "b"] } }),
    ).toBe("1 персонаж, 2 термина");
  });

  it("explains a refused command and hides service files of the CLI", () => {
    const denied: ToolStep = {
      name: "run_command",
      ok: false,
      summary: "failed",
      info: { denied: true, text: "python -c 1" },
    };
    expect(`${stepTitle(denied)}: ${stepResult(denied)}`).toBe(
      "Хотел выполнить команду: ReTR не разрешает",
    );
    expect(stepFacts(denied)[0]).toEqual(["Команда", "python -c 1"]);
    expect(stepTitle({ name: "File ../../brain/output.txt", ok: true })).toBe(
      "Открыл служебный файл",
    );
  });

  it("joins the parts of one long read", () => {
    const part = (from: number, to: number, file_id = 6): ToolStep => ({
      name: "read_scene",
      ok: true,
      ms: 100,
      info: { file: "mod.rpy", file_id, from, to, count: to - from + 1, total: 312 },
    });
    const merged = mergeReads([part(1, 80), part(81, 160), part(1, 5, 7), part(300, 312)]);
    expect(merged.map(stepResult)).toEqual([
      "реплики 1–160 из 312",
      "реплики 1–5 из 312",
      "реплики 300–312 из 312",
    ]);
    expect(merged[0].ms).toBe(200);
    expect(runTotals(merged).text).toBe("прочитал 178 реплик");
  });

  it("folds a run of service files of the CLI into one step", () => {
    const file = { name: "read_file", ok: true, ms: 40 };
    const merged = mergeReads([file, file, { name: "get_bible", ok: true }, file]);
    expect(merged.map((s) => stepTitle(s))).toEqual([
      "Открыл служебные файлы",
      "Сверился с Библией",
      "Открыл служебный файл",
    ]);
    expect(merged[0].ms).toBe(80);
  });
});
