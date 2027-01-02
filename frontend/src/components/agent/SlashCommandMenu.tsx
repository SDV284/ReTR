import { type Msg, msg, t } from "../../i18n";

export interface SlashCommandDef {
  command: string;
  label: string;
  description: Msg;
  /** Если true — вставляет команду с пробелом в поле ввода вместо немедленного запуска. */
  needsArg?: boolean;
}

export const SLASH_COMMANDS: ReadonlyArray<SlashCommandDef> = [
  {
    command: "/qa",
    label: "/qa",
    description: msg("Проверить весь проект"),
  },
  {
    command: "/sync",
    label: "/sync",
    description: msg("Записать перевод в игру"),
  },
  {
    command: "/bible",
    label: "/bible",
    description: msg("Открыть Библию"),
  },
  {
    command: "/compact",
    label: "/compact",
    description: msg("Сжать контекст чата"),
  },
  {
    command: "/batch",
    label: "/batch",
    description: msg("Пакетный перевод"),
  },
  {
    command: "/workbench",
    label: "/workbench",
    description: msg("Открыть «Редактор»"),
  },
  {
    command: "/search ",
    label: "/search",
    description: msg("Найти реплики по проекту"),
    needsArg: true,
  },
];

export function filterSlashCommands(input: string): SlashCommandDef[] {
  if (!input.startsWith("/") || input.includes("\n")) return [];
  const token = input.trimStart();
  // Если после команды уже введён аргумент (например `/search hello`), меню скрываем.
  if (token.includes(" ")) return [];
  const q = token.toLowerCase();
  return SLASH_COMMANDS.filter(
    (c) =>
      c.command.toLowerCase().startsWith(q) ||
      c.label.toLowerCase().includes(q.slice(1)) ||
      t(c.description).toLowerCase().includes(q.slice(1)),
  );
}

interface SlashCommandMenuProps {
  items: SlashCommandDef[];
  selectedIndex: number;
  onSelect: (cmd: SlashCommandDef) => void;
  onHover: (idx: number) => void;
}

export function SlashCommandMenu({
  items,
  selectedIndex,
  onSelect,
  onHover,
}: SlashCommandMenuProps) {
  if (items.length === 0) return null;

  return (
    <div
      className="slash-menu bracket"
      role="listbox"
      aria-label={t("Команды")}
      data-testid="slash-command-menu"
    >
      {items.map((item, idx) => (
        <button
          key={item.command}
          type="button"
          role="option"
          aria-selected={idx === selectedIndex}
          className={`slash-item ${idx === selectedIndex ? "active" : ""}`}
          onMouseEnter={() => onHover(idx)}
          onMouseDown={(e) => {
            e.preventDefault();
            onSelect(item);
          }}
          data-testid={`slash-opt-${item.command.trim().replace("/", "")}`}
        >
          <span className="slash-cmd">{item.label}</span>
          <span className="slash-desc">{t(item.description)}</span>
        </button>
      ))}
    </div>
  );
}
