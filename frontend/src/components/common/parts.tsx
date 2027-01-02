/** Общие элементы нового интерфейса: строки настроек, меню, полосы прогресса и ошибок. */

import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { type Msg, t } from "../../i18n";
import type { LineProgress } from "../../api/types";
import { IconAlert, IconClose, IconMore } from "./Icons";

/** Состояния строк к общему числу: утверждено, черновики, ждут решения, пусто. */
export function ProgressBar({ progress }: { progress: LineProgress }) {
  const parts = [
    ["approved", progress.approved],
    ["draft", progress.draft],
    ["staged", progress.staged],
    ["empty", progress.untranslated],
  ] as const;
  return (
    <span className="pbar" aria-hidden="true">
      {parts.map(([kind, n]) =>
        n > 0 ? <i key={kind} className={kind} style={{ flex: `${n} 1 0` }} /> : null,
      )}
    </span>
  );
}

/** Число, которое при смене прокручивается вверх или вниз. */
export function Rolling({ value }: { value: number }) {
  const [shown, setShown] = useState({ value, dir: "" });
  if (shown.value !== value) {
    setShown({ value, dir: value > shown.value ? "is-up" : "is-down" });
  }
  return (
    <span key={value} className={`rolling ${shown.dir}`}>
      {value}
    </span>
  );
}

/** Полоса идущей работы. Без `percent` показывает, что работа идёт, но объём неизвестен. */
export function WorkBar({ percent, label }: { percent: number | null; label: string }) {
  return (
    <span
      className="workbar"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent ?? undefined}
    >
      <i className="is-running" style={{ width: `${percent ?? 100}%` }} />
    </span>
  );
}

export function Row({
  title,
  hint,
  disabled,
  children,
}: {
  title: string;
  hint?: ReactNode;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <div className={`row ${disabled ? "is-off" : ""}`}>
      <span className="row-text">
        {title}
        {hint && <small>{hint}</small>}
      </span>
      <span className="row-control">{children}</span>
    </div>
  );
}

export function SwitchRow({
  title,
  hint,
  checked,
  onChange,
  testId,
}: {
  title: string;
  hint?: ReactNode;
  checked: boolean;
  onChange: (next: boolean) => void;
  testId?: string;
}) {
  const hintId = useId();
  return (
    <button
      type="button"
      className="row"
      role="switch"
      aria-checked={checked}
      aria-label={title}
      aria-describedby={hint ? hintId : undefined}
      onClick={() => onChange(!checked)}
      data-testid={testId}
    >
      <span className="row-text">
        {title}
        {hint && <small id={hintId}>{hint}</small>}
      </span>
      <i className="switch" />
    </button>
  );
}

export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  testId,
}: {
  label: string;
  options: ReadonlyArray<{ id: T; label: string | Msg }>;
  value: T;
  onChange: (id: T) => void;
  testId?: (id: T) => string;
}) {
  return (
    <span className="segmented" role="group" aria-label={label}>
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          aria-pressed={o.id === value}
          onClick={() => onChange(o.id)}
          data-testid={testId?.(o.id)}
        >
          {t(o.label)}
        </button>
      ))}
    </span>
  );
}

export function ErrorStrip({
  title,
  detail,
  onClose,
  children,
}: {
  title: string;
  detail?: ReactNode;
  onClose?: () => void;
  children?: ReactNode;
}) {
  return (
    <div className="error-strip" role="alert">
      <IconAlert size={18} />
      <span className="error-strip-text">
        {title}
        {detail && <small>{detail}</small>}
      </span>
      {children}
      {onClose && (
        <button type="button" className="tool" onClick={onClose} aria-label={t("Скрыть")}>
          <IconClose size={14} />
        </button>
      )}
    </div>
  );
}

export interface MenuItem {
  id: string;
  label: string;
  icon?: ReactNode;
  /** Приглушённая подпись справа. */
  note?: string;
  danger?: boolean;
  /** Отделить чертой от пунктов выше. */
  separated?: boolean;
  disabled?: boolean;
  run: () => void;
}

/** Нижний край области, в которой меню видно целиком. */
export function visibleBottom(el: HTMLElement): number {
  for (let p = el.parentElement; p; p = p.parentElement) {
    if (getComputedStyle(p).overflowY !== "visible") {
      return Math.min(window.innerHeight, p.getBoundingClientRect().bottom);
    }
  }
  return window.innerHeight;
}

/** Кнопка «···» со списком действий: стрелки, Escape и клик мимо закрывают его как обычно. */
export function ActionMenu({
  label,
  items,
  testId,
  trigger: triggerContent,
  onOpen,
}: {
  label: string;
  items: MenuItem[];
  testId?: string;
  /** Подпись вместо «···». */
  trigger?: ReactNode;
  onOpen?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLSpanElement>(null);
  const [up, setUp] = useState(false);

  useLayoutEffect(() => {
    const el = open ? menu.current : null;
    setUp(el !== null && el.getBoundingClientRect().bottom > visibleBottom(el));
  }, [open]);

  useEffect(() => {
    if (!open) return;
    root.current?.querySelector<HTMLElement>('[role="menuitem"]:not(:disabled)')?.focus();
    const outside = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    window.addEventListener("mousedown", outside, true);
    return () => window.removeEventListener("mousedown", outside, true);
  }, [open]);

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (!open) return;
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      trigger.current?.focus();
      return;
    }
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    e.preventDefault();
    const list = Array.from(
      root.current?.querySelectorAll<HTMLElement>('[role="menuitem"]:not(:disabled)') ?? [],
    );
    const at = list.indexOf(document.activeElement as HTMLElement);
    list[(at + (e.key === "ArrowDown" ? 1 : -1) + list.length) % list.length]?.focus();
  };

  return (
    <span className="menu-root" ref={root} onKeyDown={onKeyDown}>
      <button
        ref={trigger}
        type="button"
        className="tool menu-trigger"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={label}
        title={label}
        onClick={() => {
          if (!open) onOpen?.();
          setOpen(!open);
        }}
        data-testid={testId}
      >
        {triggerContent ?? <IconMore size={16} />}
      </button>
      {open && (
        <span ref={menu} className={`menu ${up ? "is-up" : ""}`} role="menu" aria-label={label}>
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              className={`${item.danger ? "is-danger" : ""} ${item.separated ? "is-separated" : ""}`}
              disabled={item.disabled}
              onClick={() => {
                setOpen(false);
                trigger.current?.focus();
                item.run();
              }}
              data-testid={testId ? `${testId}-${item.id}` : undefined}
            >
              {item.icon}
              {item.label}
              {item.note && <small>{item.note}</small>}
            </button>
          ))}
        </span>
      )}
    </span>
  );
}
