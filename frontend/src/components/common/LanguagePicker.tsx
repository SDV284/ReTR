/** Выбор языка из списка с поиском. Для перевода можно ввести и своё имя папки. */

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { t } from "../../i18n";
import {
  isValidFolder,
  LANGUAGES,
  type Language,
  languageByCode,
  languageName,
  languageOf,
  folderTitle,
} from "../../utils/languages";
import { IconChevronDown } from "./Icons";
import { visibleBottom } from "./parts";

const COMMON_TARGETS = "ru en es pt de fr it pl tr zh-CN ja ko".split(" ");
const COMMON_SOURCES = "en ja zh-CN zh-TW ko ru es fr de".split(" ");

/** Перевод, который уже есть в игре. */
export interface ExistingLanguage {
  folder: string;
  percent: number | null;
}

interface ListProps {
  /** `source`: язык оригинала, у него код вместо папки, а пустое значение — «Определит модель». */
  kind: "source" | "target";
  value: string;
  existing?: ReadonlyArray<ExistingLanguage>;
  onPick: (value: string) => void;
}

type Option = { value: string; name: string; note?: string; mono?: boolean };
type Row = { heading: string } | { hint: string } | Option;

const isOption = (row: Row): row is Option => "value" in row;

function buildRows(
  kind: ListProps["kind"],
  query: string,
  existing: ReadonlyArray<ExistingLanguage>,
): Row[] {
  const q = query.trim().toLowerCase();
  const isSource = kind === "source";
  const matches = (l: Language) =>
    !q || [l.ru, l.en, l.folder, l.code].some((text) => text.toLowerCase().includes(q));
  const option = (l: Language): Option =>
    isSource
      ? { value: l.code, name: languageName(l) }
      : { value: l.folder, name: languageName(l), note: l.folder, mono: true };
  const rows: Row[] = [];

  if (isSource && !q) rows.push({ value: "", name: t("Определит модель") });

  const here = existing
    .filter(({ folder }) => {
      const known = languageOf(folder);
      return folder.toLowerCase().includes(q) || (known !== undefined && matches(known));
    })
    .map(({ folder, percent }) => ({
      value: folder,
      name: folderTitle(folder),
      note: percent === null ? folder : `${percent}%`,
      mono: percent === null,
    }));
  if (here.length > 0) rows.push({ heading: t("Уже в игре") }, ...here);

  const taken = new Set(existing.map(({ folder }) => languageOf(folder)?.code));
  const free = LANGUAGES.filter((l) => !taken.has(l.code) && matches(l)).sort((a, b) =>
    languageName(a).localeCompare(languageName(b)),
  );
  if (q) {
    const starts = (l: Language) =>
      [languageName(l), l.folder].some((text) => text.toLowerCase().startsWith(q));
    free.sort((a, b) => Number(starts(b)) - Number(starts(a)));
    if (free.length > 0 && here.length > 0) rows.push({ heading: t("Новый перевод") });
    rows.push(...free.map(option));
  } else {
    const common = (isSource ? COMMON_SOURCES : COMMON_TARGETS).flatMap(
      (code) => free.find((l) => l.code === code) ?? [],
    );
    rows.push({ heading: t("Частые") }, ...common.map(option));
    rows.push({ heading: t("Все языки") });
    rows.push(...free.filter((l) => !common.includes(l)).map(option));
  }

  const own = query.trim();
  const known = languageOf(own) ?? here.find((h) => h.value.toLowerCase() === q);
  if (!isSource && own && !known && isValidFolder(own)) {
    rows.push(
      { heading: t("Своё имя папки") },
      { value: own, name: own, note: `game/tl/${own}`, mono: true },
    );
  } else if (rows.length === 0) {
    rows.push({
      hint: isSource
        ? t("Такого языка в списке нет. Оставьте «Определит модель».")
        : /^[\x20-\x7e]+$/.test(own)
          ? t(
              "Ren’Py не примет такое имя папки. Подойдут латинские буквы, цифры и «_», первой должна быть буква.",
            )
          : t("Такого языка в списке нет. Можно ввести своё имя папки латинскими буквами."),
    });
  }
  return rows;
}

/** Сам список. Закрывается выбором, Escape и нажатием мимо. */
export function LanguageList({
  kind,
  value,
  existing = [],
  onPick,
  onClose,
}: ListProps & { onClose: () => void }) {
  const [query, setQuery] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [up, setUp] = useState(false);
  const rows = buildRows(kind, query, existing);
  const options = rows.filter(isOption);
  const [active, setActive] = useState(() =>
    Math.max(
      0,
      options.findIndex((o) => o.value.toLowerCase() === value.toLowerCase()),
    ),
  );

  useLayoutEffect(() => {
    const el = root.current;
    const anchor = el?.parentElement?.getBoundingClientRect();
    if (!el || !anchor) return;
    const box = el.getBoundingClientRect();
    setUp(box.bottom > visibleBottom(el) && anchor.top > box.height + 8);
  }, []);

  useEffect(() => {
    list.current?.querySelector(".is-active")?.scrollIntoView?.({ block: "nearest" });
  }, [active, query]);

  useEffect(() => {
    const outside = (e: MouseEvent) => {
      if (!root.current?.parentElement?.contains(e.target as Node)) onClose();
    };
    window.addEventListener("mousedown", outside, true);
    return () => window.removeEventListener("mousedown", outside, true);
  }, [onClose]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "Enter") {
      // Иначе Enter отправил бы всю форму.
      e.preventDefault();
      if (options[active]) onPick(options[active].value);
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && options.length > 0) {
      e.preventDefault();
      setActive((at) => (at + (e.key === "ArrowDown" ? 1 : -1) + options.length) % options.length);
    }
  };

  return (
    <div ref={root} className={`lang-pop ${up ? "is-up" : ""}`} onKeyDown={onKeyDown}>
      <input
        autoFocus
        value={query}
        placeholder={kind === "source" ? t("Найти язык") : t("Найти язык или ввести имя папки")}
        aria-label={t("Найти язык")}
        spellCheck={false}
        autoComplete="off"
        onChange={(e) => {
          setQuery(e.target.value);
          setActive(0);
        }}
        data-testid="lang-search"
      />
      <div ref={list} className="lang-list" role="listbox" aria-label={t("Языки")}>
        {rows.map((row) => {
          if ("heading" in row) return <h4 key={`h-${row.heading}`}>{row.heading}</h4>;
          if ("hint" in row) return <p key="hint">{row.hint}</p>;
          const at = options.indexOf(row);
          return (
            <button
              key={`${row.value}-${at}`}
              type="button"
              role="option"
              tabIndex={-1}
              aria-selected={row.value.toLowerCase() === value.toLowerCase()}
              className={`lang-option ${at === active ? "is-active" : ""}`}
              onMouseMove={() => at !== active && setActive(at)}
              onClick={() => onPick(row.value)}
              data-testid={`lang-${row.value || "auto"}`}
            >
              <span>{row.name}</span>
              {row.note && (row.mono ? <code>{row.note}</code> : <small>{row.note}</small>)}
            </button>
          );
        })}
      </div>
    </div>
  );
}

export function sourceTitle(code: string | null | undefined): string {
  const language = languageByCode(code);
  return language ? languageName(language) : t("Определит модель");
}

/** Поле с текущим языком, которое открывает список. */
export function LanguagePicker({
  label,
  testId,
  ...props
}: ListProps & { label: string; testId?: string }) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const title =
    props.kind === "source"
      ? sourceTitle(props.value)
      : props.value
        ? folderTitle(props.value)
        : t("Выберите язык");
  return (
    <span className="lang-picker">
      <button
        ref={trigger}
        type="button"
        className="lang-trigger"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={`${label}: ${title}`}
        onClick={() => setOpen((v) => !v)}
        data-testid={testId}
      >
        <span>{title}</span>
        <IconChevronDown size={12} />
      </button>
      {open && (
        <LanguageList
          {...props}
          onPick={(value) => {
            props.onPick(value);
            close();
          }}
          onClose={close}
        />
      )}
    </span>
  );
}
