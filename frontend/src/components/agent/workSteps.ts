/** Понятные названия и итоги шагов агента вместо имён инструментов MCP. */

import { formatPlural } from "../../utils/format";

const count = (n: number, one: string, few: string, many: string) =>
  formatPlural(n, "ru", one, few, many);

export interface ToolStep {
  id?: string;
  name: string;
  ok?: boolean;
  summary?: string;
}

/** Готово / идёт сейчас / не вышло. */
const TITLES: Record<string, [string, string, string]> = {
  project_overview: ["Посмотрел состояние проекта", "Смотрю состояние проекта", "Не прочитал проект"],
  list_scenes: ["Посмотрел список меток", "Смотрю список меток", "Не прочитал список меток"],
  read_scene: ["Прочитал реплики", "Читаю реплики", "Не прочитал реплики"],
  search_entries: ["Поискал по проекту", "Ищу по проекту", "Поиск не удался"],
  get_bible: ["Сверился с Библией", "Сверяюсь с Библией", "Не прочитал Библию"],
  update_bible_rules: ["Изменил правила перевода", "Меняю правила перевода", "Не изменил правила"],
  upsert_character: ["Записал персонажа", "Записываю персонажа", "Не записал персонажа"],
  upsert_glossary_term: ["Записал термин", "Записываю термин", "Не записал термин"],
  stage_edits: ["Предложил перевод", "Предлагаю перевод", "Не записал перевод"],
  run_qa: ["Проверил перевод", "Проверяю перевод", "Проверка не удалась"],
  resolve_qa_issue: ["Закрыл замечание", "Закрываю замечание", "Не закрыл замечание"],
  upsert_qa_rule: ["Изменил правило проверки", "Меняю правило проверки", "Не изменил правило проверки"],
  start_batch_translate: [
    "Запустил пакетный перевод",
    "Запускаю пакетный перевод",
    "Не запустил пакетный перевод",
  ],
  spawn_subagent: ["Запустил субагента", "Запускаю субагента", "Не запустил субагента"],
  subagent_status: ["Проверил субагента", "Проверяю субагента", "Не узнал о субагенте"],
  cancel_subagent: ["Остановил субагента", "Останавливаю субагента", "Не остановил субагента"],
};

/** Так внешние программы отмечают шаг, который начался, но не успел закончиться. */
const UNFINISHED = "выполняется…";

export function stepTitle(step: ToolStep, live = false): string {
  const known = TITLES[step.name];
  if (!known) return step.name;
  if (step.ok === false) return known[2];
  return live && step.ok === undefined ? known[1] : known[0];
}

function countFrom(summary: string): number | null {
  const m = summary.match(/"(?:count|error_count)"\s*:\s*(\d+)/) ?? summary.match(/(\d+)/);
  return m ? Number(m[1]) : null;
}

function firstLine(text: string, max: number): string {
  const line = text.trim().split("\n")[0].trim();
  return line.length > max ? `${line.slice(0, max).trimEnd()}…` : line;
}

export function lines(n: number): string {
  return count(n, "реплика", "реплики", "реплик");
}

/** Короткий итог шага рядом с названием. Служебные ответы программ не показываем. */
export function stepResult(step: ToolStep): string {
  const raw = (step.summary ?? "").trim();
  if (step.ok === undefined || !raw) return "";
  if (step.ok === false) return raw === "failed" ? "" : firstLine(raw, 140);
  if (raw === UNFINISHED) return "не закончено";
  const n = countFrom(raw);
  switch (step.name) {
    case "read_scene":
      return n === null ? "" : lines(n);
    case "stage_edits": {
      const added = raw.match(/^\+(\d+)/);
      if (!added) return "";
      const errors = Number(raw.match(/err:\s*(\d+)/)?.[1] ?? 0);
      return lines(Number(added[1])) + (errors > 0 ? `, с ошибками: ${errors}` : "");
    }
    case "run_qa":
      if (n === null) return "";
      return n === 0 ? "замечаний нет" : count(n, "замечание", "замечания", "замечаний");
    case "project_overview": {
      const m = raw.match(/^(\d+)\D+(\d+)/);
      return m && !raw.startsWith("{")
        ? `${count(Number(m[1]), "файл", "файла", "файлов")}, ${lines(Number(m[2]))}`
        : "";
    }
    case "spawn_subagent":
      return raw.match(/\(([^()]+)\)\s*$/)?.[1] ?? "";
    case "subagent_status": {
      const status = raw.match(/^статус: (\w+)/)?.[1];
      if (!status) return "";
      if (status === "running") return "ещё работает";
      if (status === "failed") return "не справился";
      return status === "cancelled" ? "остановлен" : "закончил";
    }
    case "start_batch_translate":
      return raw.startsWith("батч:") && n !== null
        ? count(n, "часть", "части", "частей")
        : "";
    default:
      return "";
  }
}

export function isStaging(step: ToolStep): boolean {
  return step.name === "stage_edits" && step.ok === true && /^\+[1-9]/.test(step.summary ?? "");
}

/** «прочитал 14 реплик, предложил 3» и число неудачных шагов. */
export function runTotals(steps: ToolStep[]): { text: string; failed: number } {
  let read = 0;
  let proposed = 0;
  let failed = 0;
  for (const s of steps) {
    if (s.ok === false) failed += 1;
    if (!s.ok || !s.summary) continue;
    if (s.name === "read_scene") read += countFrom(s.summary) ?? 0;
    if (s.name === "stage_edits") proposed += Number(s.summary.match(/^\+(\d+)/)?.[1] ?? 0);
  }
  const parts: string[] = [];
  if (read > 0) parts.push(`прочитал ${count(read, "реплику", "реплики", "реплик")}`);
  if (proposed > 0) {
    parts.push(
      read > 0
        ? `предложил ${proposed}`
        : `предложил ${count(proposed, "реплику", "реплики", "реплик")}`,
    );
  }
  if (parts.length === 0 && steps.length > 0) {
    parts.push(count(steps.length, "шаг", "шага", "шагов"));
  }
  return { text: parts.join(", "), failed };
}
