/** Понятные названия и итоги шагов агента вместо имён инструментов MCP. */

import { type Msg, msg, plural, quoted, t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { StepInfo } from "../../api/types";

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
const TITLES: Record<string, [Msg, Msg, Msg]> = {
  project_overview: [
    msg("Посмотрел состояние проекта"),
    msg("Смотрю состояние проекта"),
    msg("Не прочитал проект"),
  ],
  list_scenes: [
    msg("Посмотрел список меток"),
    msg("Смотрю список меток"),
    msg("Не прочитал список меток"),
  ],
  read_scene: [msg("Прочитал реплики"), msg("Читаю реплики"), msg("Не прочитал реплики")],
  search_entries: [msg("Поискал по проекту"), msg("Ищу по проекту"), msg("Поиск не удался")],
  get_bible: [msg("Сверился с Библией"), msg("Сверяюсь с Библией"), msg("Не прочитал Библию")],
  update_bible_rules: [
    msg("Изменил правила перевода"),
    msg("Меняю правила перевода"),
    msg("Не изменил правила"),
  ],
  upsert_character: [
    msg("Записал персонажа"),
    msg("Записываю персонажа"),
    msg("Не записал персонажа"),
  ],
  upsert_glossary_term: [msg("Записал термин"), msg("Записываю термин"), msg("Не записал термин")],
  stage_edits: [msg("Предложил перевод"), msg("Предлагаю перевод"), msg("Не записал перевод")],
  run_qa: [msg("Проверил перевод"), msg("Проверяю перевод"), msg("Проверка не удалась")],
  resolve_qa_issue: [
    msg("Закрыл замечание"),
    msg("Закрываю замечание"),
    msg("Не закрыл замечание"),
  ],
  upsert_qa_rule: [
    msg("Изменил правило проверки"),
    msg("Меняю правило проверки"),
    msg("Не изменил правило проверки"),
  ],
  start_batch_translate: [
    msg("Запустил пакетный перевод"),
    msg("Запускаю пакетный перевод"),
    msg("Не запустил пакетный перевод"),
  ],
  spawn_subagent: [
    msg("Запустил субагента"),
    msg("Запускаю субагента"),
    msg("Не запустил субагента"),
  ],
  subagent_status: [
    msg("Проверил субагента"),
    msg("Проверяю субагента"),
    msg("Не узнал о субагенте"),
  ],
  cancel_subagent: [
    msg("Остановил субагента"),
    msg("Останавливаю субагента"),
    msg("Не остановил субагента"),
  ],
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
      return info.label ? t("метку {label}", { label: info.label }) : (info.file ?? null);
    case "search_entries":
      return info.query ? quoted(info.query) : null;
    case "upsert_character":
    case "upsert_glossary_term":
    case "spawn_subagent":
      return info.name ? quoted(info.name) : null;
    default:
      return null;
  }
}

/** Глаголы, к которым можно приставить `subject`. */
const VERBS: Record<string, [Msg, Msg, Msg]> = {
  read_scene: [msg("Прочитал"), msg("Читаю"), msg("Не прочитал")],
  search_entries: [msg("Поискал"), msg("Ищу"), msg("Не нашёл")],
  upsert_character: [
    msg("Записал персонажа"),
    msg("Записываю персонажа"),
    msg("Не записал персонажа"),
  ],
  upsert_glossary_term: [msg("Записал термин"), msg("Записываю термин"), msg("Не записал термин")],
  spawn_subagent: [
    msg("Запустил субагента"),
    msg("Запускаю субагента"),
    msg("Не запустил субагента"),
  ],
};

export function stepTitle(
  step: ToolStep,
  live = false,
  files?: ReadonlyMap<number, string>,
): string {
  const form = step.ok === false ? 2 : live && step.ok === undefined ? 1 : 0;
  if (step.info?.denied) return t("Хотел выполнить команду");
  const known = TITLES[step.name];
  if (!known && isCliFile(step))
    return step.many ? t("Открыл служебные файлы") : t("Открыл служебный файл");
  if (!known) return step.name;
  const about = subject(step.name, stepPlace(step, files));
  return about ? `${t(VERBS[step.name][form])} ${about}` : t(known[form]);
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
  return plural(n, "реплика|реплики|реплик");
}

const people = (n: number) => plural(n, "персонаж|персонажа|персонажей");
const terms = (n: number) => plural(n, "термин|термина|терминов");
const join = (...parts: Array<string | false | undefined>) => parts.filter(Boolean).join(", ");

function range(info: StepInfo): string {
  const { from = 1, to = 0, total = 0 } = info;
  if (to < from) return t("реплик нет");
  if (from === 1 && to === total) return lines(total);
  return t("{rest} из {total}", {
    rest: from === to ? t("реплика {from}", { from }) : t("реплики {from}–{to}", { from, to }),
    total,
  });
}

const SUBAGENT_STATUS: Record<string, Msg> = {
  running: msg("ещё работает"),
  failed: msg("не справился"),
  cancelled: msg("остановлен"),
  completed: msg("закончил"),
};

function resultFrom(name: string, info: StepInfo): string {
  const n = info.count ?? 0;
  switch (name) {
    case "project_overview":
      return join(plural(info.files ?? 0, "файл|файла|файлов"), lines(info.lines ?? 0));
    case "list_scenes":
      return join(plural(info.labels ?? 0, "метка|метки|меток"), info.file);
    case "read_scene":
      return join(range(info), info.label && info.file);
    case "search_entries":
      return n === 0 ? t("ничего нет") : plural(n, "совпадение|совпадения|совпадений");
    case "get_bible":
      return (
        join(
          info.characters && people(info.characters.length),
          info.terms && terms(info.terms.length),
        ) || (info.rules ? t("правила перевода") : t("пока пустая"))
      );
    case "stage_edits":
      return join(
        lines(n),
        info.file,
        Boolean(info.errors) && t("с ошибками: {errors}", { errors: info.errors ?? 0 }),
        Boolean(info.stale) && t("устарело: {stale}", { stale: info.stale ?? 0 }),
      );
    case "run_qa":
      return join(
        n === 0 ? t("замечаний нет") : plural(n, "замечание|замечания|замечаний"),
        info.label ?? info.file,
      );
    case "start_batch_translate":
      return plural(info.parts ?? 0, "часть|части|частей");
    case "spawn_subagent":
      return info.model ?? "";
    case "subagent_status":
      return info.status
        ? join(info.name, t(SUBAGENT_STATUS[info.status] ?? msg("закончил")))
        : plural(n, "субагент|субагента|субагентов");
    default:
      return "";
  }
}

/** Таблица в раскрытом шаге. */
export function stepFacts(step: ToolStep): Array<[string, string]> {
  const info = step.info ?? {};
  const facts: Array<[string, string | undefined]> = info.denied
    ? [
        [t("Команда"), info.text],
        [t("Почему нет"), t("ReTR разрешает агенту только свои инструменты")],
      ]
    : [
        [t("Инструмент"), step.name],
        [t("Причина"), info.reason],
        [t("Файл"), info.file],
        [t("Метка"), info.label],
        [t("Реплики"), step.name === "read_scene" && step.ok !== false ? range(info) : undefined],
        [t("Запрос"), info.query],
        [t("Персонажи"), info.characters?.join(", ")],
        [t("Термины"), info.terms?.join(", ")],
        [t("Замечание"), info.code],
        [t("Модель"), info.model],
        [t(TEXT_NAMES[step.name] ?? msg("Текст")), info.text],
      ];
  return facts.filter((f): f is [string, string] => Boolean(f[1]));
}

const TEXT_NAMES: Record<string, Msg> = {
  update_bible_rules: msg("Правила"),
  upsert_character: msg("Речь"),
  upsert_glossary_term: msg("Перевод"),
  resolve_qa_issue: msg("Почему"),
  upsert_qa_rule: msg("Почему"),
  spawn_subagent: msg("Задача"),
  subagent_status: msg("Ответ"),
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
  if (step.info?.denied) return t("ReTR не разрешает");
  if (step.info?.reason) return firstLine(step.info.reason, 140);
  if (step.info && step.ok) return resultFrom(step.name, step.info);
  const raw = (step.summary ?? "").trim();
  if (step.ok === undefined || !raw) return "";
  if (step.ok === false) return raw === "failed" ? "" : firstLine(tb(raw), 140);
  if (raw === UNFINISHED) return t("не закончено");
  const n = countFrom(raw);
  switch (step.name) {
    case "read_scene":
      return n === null ? "" : lines(n);
    case "stage_edits": {
      const added = raw.match(/^\+(\d+)/);
      if (!added) return "";
      const errors = Number(raw.match(/err:\s*(\d+)/)?.[1] ?? 0);
      return lines(Number(added[1])) + (errors > 0 ? t(", с ошибками: {errors}", { errors }) : "");
    }
    case "run_qa":
      if (n === null) return "";
      return n === 0 ? t("замечаний нет") : plural(n, "замечание|замечания|замечаний");
    case "project_overview": {
      const m = raw.match(/^(\d+)\D+(\d+)/);
      return m && !raw.startsWith("{")
        ? `${plural(Number(m[1]), "файл|файла|файлов")}, ${lines(Number(m[2]))}`
        : "";
    }
    case "spawn_subagent":
      return raw.match(/\(([^()]+)\)\s*$/)?.[1] ?? "";
    case "subagent_status": {
      const status = raw.match(/^статус: (\w+)/)?.[1];
      if (!status) return "";
      if (status === "running") return t("ещё работает");
      if (status === "failed") return t("не справился");
      return status === "cancelled" ? t("остановлен") : t("закончил");
    }
    case "start_batch_translate":
      return raw.startsWith("батч:") && n !== null ? plural(n, "часть|части|частей") : "";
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
    if (s.name === "read_scene")
      read += s.info ? (s.info.count ?? 0) : (countFrom(s.summary ?? "") ?? 0);
    if (s.name === "stage_edits") proposed += proposedBy(s);
  }
  const parts: string[] = [];
  if (read > 0)
    parts.push(t("прочитал {count}", { count: plural(read, "реплику|реплики|реплик") }));
  if (proposed > 0) {
    parts.push(
      read > 0
        ? t("предложил {proposed}", { proposed })
        : t("предложил {count}", {
            count: plural(proposed, "реплику|реплики|реплик"),
          }),
    );
  }
  if (parts.length === 0 && steps.length > 0) {
    parts.push(plural(steps.length, "шаг|шага|шагов"));
  }
  return { text: parts.join(", "), failed };
}
