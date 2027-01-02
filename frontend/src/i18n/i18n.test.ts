import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import ts from "typescript";
import { afterEach, describe, expect, it } from "vitest";
import { applyUiLanguage, decimal, plural, quoted, t } from ".";
import { tb, tbNotices } from "./backend";
import backend from "./backend.en.json";
import en from "./en.json";

const SRC = join(process.cwd(), "src");
const CYRILLIC = /[А-Яа-яЁё]/;
const KEY_ARG: Record<string, number> = { t: 0, msg: 0, plural: 1, pluralWord: 1 };

/** Русские слова, которые не показывают: их сравнивают с данными или хранят в базе. */
const DATA = [
  /^utils\/languages\.ts: /,
  /^components\/bible\/bibleDrafts\.ts: /,
  /^components\/bible\/CharacterForm\.tsx: (ты|вы|на «.*)$/,
  /^components\/agent\/workSteps\.ts: (выполняется…|батч:)$/,
  /^components\/common\/QuotaLimits\.tsx: ч$/,
  /^store\/retr\.ts: (Новый чат|Новая сессия|Основная сессия)$/,
];

/** Тексты Rust, которые читает модель или сравнивает код: интерфейс их не показывает. */
const RUST_INTERNAL_FILES =
  /retr-agent\/src\/(prompts|titles|handoff)\.rs|retr-mcp\/src\/|rpy-ai\/src\/|turns\.rs|schema\.rs/;
const RUST_INTERNAL = [
  // Запросы к модели и ответы на её вызовы.
  /^(Пользователь|Агент)$/,
  /^(Ты |Используй только |Командная строка, |Принято, продолжаю |\[Сводка предыдущей )/,
  /Запрос пользователя:/,
  // Отметка незаконченного шага, её узнаёт `workSteps.ts`.
  /^выполняется…$/,
  // Разбор текста.
  /^\(\?i\)/,
  /^[аеёиоуыэюяіїєўмхвгМХВГЕ]+$/,
  /^\/?[а-яё]+$/,
  /^<удалена>$/,
  // Названия чатов переводит `chatTitle`.
  /^(Новая|Основная) сессия$/,
  // Число подставлено сразу, работает общий шаблон «{}ч».
  /^\d[чд]$/,
  // Хвост ответа, его разбирает `tbNotices`.
  /\n\n\[Остановлено пользователем\]$/,
  // Только для журнала и паники.
  /^чётность проверена$/,
  /^rpy-rpa: /,
  /^generate_tl_manifest /,
];

const keys = new Set<string>();
const bare: string[] = [];

function visit(node: ts.Node, file: string): void {
  if (ts.isCallExpression(node) && ts.isIdentifier(node.expression)) {
    const arg = node.arguments[KEY_ARG[node.expression.text] ?? -1];
    if (arg && ts.isStringLiteralLike(arg)) {
      keys.add(arg.text);
      node.arguments.filter((a) => a !== arg).forEach((a) => visit(a, file));
      return;
    }
  }
  const text = ts.isTemplateExpression(node)
    ? node.head.text + node.templateSpans.map((s) => s.literal.text).join("…")
    : ts.isStringLiteralLike(node) || ts.isJsxText(node)
      ? node.text.trim()
      : "";
  if (CYRILLIC.test(text) && !ts.isLiteralTypeNode(node.parent)) bare.push(`${file}: ${text}`);
  ts.forEachChild(node, (child) => visit(child, file));
}

for (const name of readdirSync(SRC, { recursive: true }) as string[]) {
  if (!/\.tsx?$/.test(name) || /\.test\.|^i18n/.test(name)) continue;
  const path = join(SRC, name);
  const kind = name.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  const source = ts.createSourceFile(
    path,
    readFileSync(path, "utf8"),
    ts.ScriptTarget.Latest,
    true,
    kind,
  );
  visit(source, relative(SRC, path).replace(/\\/g, "/"));
}

/** Строка Rust в том виде, в каком она лежит в словаре: значения заменены на `{}`. */
function rustKey(literal: string): string {
  return literal
    .replace(/\\\r?\n\s*/g, "")
    .replace(/\\n/g, "\n")
    .replace(/\\"/g, '"')
    .replace(/\\\\/g, "\\")
    .replace(/(?<!\{)\{[\w.:?]*\}(?!\})/g, "{}")
    .replace(/\{\{\{\w+\}\}\}/g, "{{}}")
    .trim();
}

function rustLiterals(): Map<string, string> {
  const found = new Map<string, string>();
  const root = join(process.cwd(), "..");
  for (const dir of ["crates", "src-tauri/src"]) {
    for (const name of readdirSync(join(root, dir), { recursive: true }) as string[]) {
      const file = `${dir}/${name}`.replace(/\\/g, "/");
      if (!file.endsWith(".rs") || file.includes("/tests/") || RUST_INTERNAL_FILES.test(file)) {
        continue;
      }
      const code = readFileSync(join(root, file), "utf8").split(/#\[cfg\(test\)\]\r?\nmod /)[0];
      for (const m of code.matchAll(
        /\/\/[^\n]*|r#"([\s\S]*?)"#|"((?:[^"\\]|\\[\s\S])*)"|'(?:[^'\\]|\\.)'/g,
      )) {
        const text = m[1] ?? m[2] ?? "";
        if (CYRILLIC.test(text)) found.set(rustKey(text), file);
      }
    }
  }
  return found;
}

const catalog = en as Record<string, string>;
const params = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();

describe("English catalog", () => {
  it("translates every text and holds nothing extra", () => {
    expect([...keys].filter((k) => !(k in catalog))).toEqual([]);
    expect(Object.keys(catalog).filter((k) => !keys.has(k))).toEqual([]);
  });

  it("keeps parameters, plural forms and outer spaces", () => {
    for (const [ru, text] of Object.entries(catalog)) {
      expect(params(text), ru).toEqual(params(ru));
      if (ru.includes("|")) {
        expect([ru.split("|").length, text.split("|").length], ru).toEqual([3, 2]);
      }
      expect([/^ /.test(text), / $/.test(text)], ru).toEqual([/^ /.test(ru), / $/.test(ru)]);
      if (ru !== "Русский") expect(text, ru).not.toMatch(CYRILLIC);
    }
  });

  it("leaves no visible Russian text outside t() and msg()", () => {
    expect(bare.filter((line) => !DATA.some((known) => known.test(line)))).toEqual([]);
  });
});

describe("backend messages", () => {
  const literals = rustLiterals();
  const messages = backend as Record<string, string>;
  // Приставку «{}» перед подписью разбирает сам переводчик, в словаре её нет.
  const has = (key: string) =>
    [key, key.replace(/^\{\}/, ""), `${key} {}`].some((k) => k in messages);

  it("covers every visible Rust message", () => {
    const missing = [...literals].filter(
      ([key]) => !has(key) && !RUST_INTERNAL.some((known) => known.test(key)),
    );
    expect(missing.map(([key, file]) => `${file}: ${key}`)).toEqual([]);
  });

  it("holds no keys that Rust no longer writes", () => {
    const rust = [...literals.keys()];
    const sidecar = readFileSync(join(process.cwd(), "../sidecar/unrpyc/tl_gen.py"), "utf8");
    const stale = Object.keys(messages).filter(
      (k) =>
        !rust.some((text) => text.endsWith(k) || `${text} {}` === k) &&
        !k.split("{}").every((part) => sidecar.includes(part.slice(0, 30))),
    );
    expect(stale).toEqual([]);
  });

  it("uses as many values as the message has", () => {
    for (const [key, text] of Object.entries(messages)) {
      expect(text, key).not.toMatch(CYRILLIC);
      expect((text.match(/\{\d*\}/g) ?? []).length, key).toBe((key.match(/\{\}/g) ?? []).length);
    }
  });

  it("translates nested, joined and already stored messages", () => {
    expect(tb("персонаж `e`")).toBe("персонаж `e`");
    applyUiLanguage("en");
    expect(tb("Agent: персонаж `e`")).toBe("Agent: character `e`");
    expect(tb("Ход агента: Библия (3 изм.: 2 перс., 1 терм.)")).toBe(
      "Agent turn: Bible (3 changes: 2 char., 1 term.)",
    );
    expect(tb("Утверждено: метка начало")).toBe("Approved: label начало");
    expect(tb("Несовпадение тегов Ren'Py (потеряны: {i}; лишние: {b})")).toBe(
      "Ren'Py tags don't match (missing: {i}; extra: {b})",
    );
    expect(tb("AI provider error: нет связи с OpenCode: timeout")).toBe(
      "AI provider error: no connection to OpenCode: timeout",
    );
    expect(tb("Codex завершился без ответа (код неизвестен)")).toBe(
      "Codex exited without a reply (code unknown)",
    );
    expect(tb("5ч лимит")).toBe("5h limit");
    expect(tb("Мой ключ")).toBe("Мой ключ");
    expect(tb("Прочитал сцену, всё хорошо.")).toBe("Прочитал сцену, всё хорошо.");
    expect(tbNotices("Готово, правила соблюдены.\n\n[Остановлено пользователем]")).toBe(
      "Готово, правила соблюдены.\n\n[Stopped by the user]",
    );
  });

  afterEach(() => applyUiLanguage("ru"));
});

describe("interface language", () => {
  afterEach(() => applyUiLanguage("ru"));

  it("switches texts, plurals, quotes and numbers", () => {
    applyUiLanguage("ru");
    expect(plural(21, "файл|файла|файлов")).toBe("21 файл");
    expect(plural(3, "файл|файла|файлов")).toBe("3 файла");
    expect(plural(11, "файл|файла|файлов")).toBe("11 файлов");
    expect([quoted("x"), decimal(1.25), decimal(2)]).toEqual(["«x»", "1,3", "2"]);

    applyUiLanguage("en");
    expect(document.documentElement.lang).toBe("en");
    expect(t("Отмена")).toBe("Cancel");
    expect(plural(1, "файл|файла|файлов")).toBe("1 file");
    expect(plural(21, "файл|файла|файлов")).toBe("21 files");
    expect([quoted("x"), decimal(1.2)]).toEqual(["“x”", "1.2"]);
  });

  it("does not touch braces in parameter values", () => {
    expect(t("Открыть папку: {title}", { title: "{title}{b}" })).toBe("Открыть папку: {title}{b}");
  });
});
