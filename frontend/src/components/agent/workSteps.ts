/** Понятные названия и итоги шагов агента вместо имён инструментов MCP. */

import type { StepInfo } from "../../api/types";
import { formatPlural } from "../../utils/format";

const count = (n: number, one: string, few: string, many: string) =>
  formatPlural(n, "ru", one, few, many);

export interface ToolStep {
  id?: string;
  name: string;
  ok?: boolean;
  summary?: string;
  args?: unknown;
  info?: StepInfo;
  ms?: number;
  /** Склеен из нескольких одинаковых. */
  many?: boolean;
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

/** Свои инструменты программ: ими она читает описания инструментов и пробует выполнять команды. */
const CLI_FILES = /^(file |read_file$|view_file$|read$|list_dir$|glob$|grep)/i;

const isCliFile = (step: ToolStep) => CLI_FILES.test(step.name);

/** Файл, метка или запрос: из ответа, а пока его нет, из аргументов вызова. */
export function stepPlace(step: ToolStep, files?: ReadonlyMap<number, string>): StepInfo {
  if (step.info) return step.info;
  const args = (step.args ?? {}) as Record<string, unknown>;
  const text = (v: unknown) => (typeof v === "string" && v ? v : undefined);
  return {
    file: typeof args.file_id === "number" ? files?.get(args.file_id) : undefined,
    label: text(args.scene_label),
    query: text(args.query),
    name: text(args.title) ?? text(args.translated_name) ?? text(args.source_term),
  };
}

/** Окончание названия, когда известно, о чём шаг: «Прочитал метку rooftop». */
function subject(name: string, info: StepInfo): string | null {
  switch (name) {
    case "read_scene":
      return info.label ? `метку ${info.label}` : (info.file ?? null);
    case "search_entries":
      return info.query ? `«${info.query}»` : null;
    case "upsert_character":
    case "upsert_glossary_term":
    case "spawn_subagent":
      return info.name ? `«${info.name}»` : null;
    default:
      return null;
  }
}

/** Глаголы, к которым можно приставить `subject`. */
const VERBS: Record<string, [string, string, string]> = {
  read_scene: ["Прочитал", "Читаю", "Не прочитал"],
  search_entries: ["Поискал", "Ищу", "Не нашёл"],
  upsert_character: ["Записал персонажа", "Записываю персонажа", "Не записал персонажа"],
  upsert_glossary_term: ["Записал термин", "Записываю термин", "Не записал термин"],
  spawn_subagent: ["Запустил субагента", "Запускаю субагента", "Не запустил субагента"],
};

export function stepTitle(
  step: ToolStep,
  live = false,
  files?: ReadonlyMap<number, string>,
): string {
  const form = step.ok === false ? 2 : live && step.ok === undefined ? 1 : 0;
  if (step.info?.denied) return "Хотел выполнить команду";
  const known = TITLES[step.name];
  if (!known && isCliFile(step)) return step.many ? "Открыл служебные файлы" : "Открыл служебный файл";
  if (!known) return step.name;
  const about = subject(step.name, stepPlace(step, files));
  return about ? `${VERBS[step.name][form]} ${about}` : known[form];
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

const people = (n: number) => count(n, "персонаж", "персонажа", "персонажей");
const terms = (n: number) => count(n, "термин", "термина", "терминов");
const join = (...parts: Array<string | false | undefined>) => parts.filter(Boolean).join(", ");

function range(info: StepInfo): string {
  const { from = 1, to = 0, total = 0 } = info;
  if (to < from) return "реплик нет";
  if (from === 1 && to === total) return lines(total);
  return `${from === to ? `реплика ${from}` : `реплики ${from}–${to}`} из ${total}`;
}

const SUBAGENT_STATUS: Record<string, string> = {
  running: "ещё работает",
  failed: "не справился",
  cancelled: "остановлен",
  completed: "закончил",
};

function resultFrom(name: string, info: StepInfo): string {
  const n = info.count ?? 0;
  switch (name) {
    case "project_overview":
      return join(
        count(info.files ?? 0, "файл", "файла", "файлов"),
        lines(info.lines ?? 0),
      );
    case "list_scenes":
      return join(count(info.labels ?? 0, "метка", "метки", "меток"), info.file);
    case "read_scene":
      return join(range(info), info.label && info.file);
    case "search_entries":
      return n === 0 ? "ничего нет" : count(n, "совпадение", "совпадения", "совпадений");
    case "get_bible":
      return (
        join(
          info.characters && people(info.characters.length),
          info.terms && terms(info.terms.length),
        ) || (info.rules ? "правила перевода" : "пока пустая")
      );
    case "stage_edits":
      return join(
        lines(n),
        info.file,
        Boolean(info.errors) && `с ошибками: ${info.errors}`,
        Boolean(info.stale) && `устарело: ${info.stale}`,
      );
    case "run_qa":
      return join(
        n === 0 ? "замечаний нет" : count(n, "замечание", "замечания", "замечаний"),
        info.label ?? info.file,
      );
    case "start_batch_translate":
      return count(info.parts ?? 0, "часть", "части", "частей");
    case "spawn_subagent":
      return info.model ?? "";
    case "subagent_status":
      return info.status
        ? join(info.name, SUBAGENT_STATUS[info.status] ?? "закончил")
        : count(n, "субагент", "субагента", "субагентов");
    default:
      return "";
  }
}

/** Таблица в раскрытом шаге. */
export function stepFacts(step: ToolStep): Array<[string, string]> {
  const info = step.info ?? {};
  const facts: Array<[string, string | undefined]> = info.denied
    ? [
        ["Команда", info.text],
        ["Почему нет", "ReTR разрешает агенту только свои инструменты"],
      ]
    : [
        ["Инструмент", step.name],
        ["Причина", info.reason],
        ["Файл", info.file],
        ["Метка", info.label],
        ["Реплики", step.name === "read_scene" && step.ok !== false ? range(info) : undefined],
        ["Запрос", info.query],
        ["Персонажи", info.characters?.join(", ")],
        ["Термины", info.terms?.join(", ")],
        ["Замечание", info.code],
        ["Модель", info.model],
        [TEXT_NAMES[step.name] ?? "Текст", info.text],
      ];
  return facts.filter((f): f is [string, string] => Boolean(f[1]));
}

const TEXT_NAMES: Record<string, string> = {
  update_bible_rules: "Правила",
  upsert_character: "Речь",
  upsert_glossary_term: "Перевод",
  resolve_qa_issue: "Почему",
  upsert_qa_rule: "Почему",
  spawn_subagent: "Задача",
  subagent_status: "Ответ",
};

/**
 * Длинный файл агент читает частями. Идущие друг за другом части показываем одним шагом,
 * иначе журнал состоит из одинаковых строк. То же со служебными файлами самих программ.
 */
export function mergeReads(steps: ToolStep[]): ToolStep[] {
  const out: ToolStep[] = [];
  for (const step of steps) {
    const prev = out[out.length - 1];
    const a = prev?.info;
    const b = step.info;
    if (
      prev?.name === "read_scene" &&
      step.name === "read_scene" &&
      prev.ok &&
      step.ok &&
      a?.to &&
      b?.from === a.to + 1 &&
      a.file_id === b.file_id &&
      a.label === b.label
    ) {
      out[out.length - 1] = {
        ...prev,
        ms: (prev.ms ?? 0) + (step.ms ?? 0),
        info: { ...a, to: b.to, count: (a.count ?? 0) + (b.count ?? 0) },
      };
    } else if (prev?.ok && step.ok && !a && !b && isCliFile(prev) && isCliFile(step)) {
      out[out.length - 1] = { ...prev, ms: (prev.ms ?? 0) + (step.ms ?? 0), many: true };
    } else {
      out.push(step);
    }
  }
  return out;
}

/** Короткий итог шага рядом с названием. Служебные ответы программ не показываем. */
export function stepResult(step: ToolStep): string {
  if (step.info?.denied) return "ReTR не разрешает";
  if (step.info?.reason) return firstLine(step.info.reason, 140);
  if (step.info && step.ok) return resultFrom(step.name, step.info);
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

function proposedBy(step: ToolStep): number {
  return step.info ? (step.info.count ?? 0) : Number(step.summary?.match(/^\+(\d+)/)?.[1] ?? 0);
}

export function isStaging(step: ToolStep): boolean {
  return step.name === "stage_edits" && step.ok === true && proposedBy(step) > 0;
}

/** «прочитал 14 реплик, предложил 3» и число неудачных шагов. */
export function runTotals(steps: ToolStep[]): { text: string; failed: number } {
  let read = 0;
  let proposed = 0;
  let failed = 0;
  for (const s of steps) {
    if (s.ok === false) failed += 1;
    if (!s.ok) continue;
    if (s.name === "read_scene") read += s.info ? (s.info.count ?? 0) : (countFrom(s.summary ?? "") ?? 0);
    if (s.name === "stage_edits") proposed += proposedBy(s);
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
