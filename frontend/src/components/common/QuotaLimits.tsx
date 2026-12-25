import type { HarnessQuotaInfo, QuotaWindow } from "../../api/types";
import { formatPlural } from "../../utils/format";

function windowLabel(label: string): string {
  const m = label.trim().match(/^(\d+)\s*([чд])/i);
  if (!m) return label;
  const n = Number(m[1]);
  if (m[2].toLowerCase() === "ч") return formatPlural(n, "ru", "час", "часа", "часов");
  return n === 7 ? "Неделя" : formatPlural(n, "ru", "день", "дня", "дней");
}

/** «обновится в 23:40», «обновится завтра в 00:40», «обновится в понедельник», «обновится 3 января». */
export function resetText(at: number | null | undefined, now = new Date()): string | null {
  if (!at || at * 1000 <= now.getTime()) return null;
  const when = new Date(at * 1000);
  const days = (at * 1000 - now.getTime()) / 86_400_000;
  const time = when.toLocaleTimeString("ru", { hour: "2-digit", minute: "2-digit" });
  if (when.toDateString() === now.toDateString()) return `обновится в ${time}`;
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  if (when.toDateString() === tomorrow.toDateString()) return `обновится завтра в ${time}`;
  if (days < 6) {
    const NAMES = [
      "в воскресенье",
      "в понедельник",
      "во вторник",
      "в среду",
      "в четверг",
      "в пятницу",
      "в субботу",
    ];
    return `обновится ${NAMES[when.getDay()]}`;
  }
  return `обновится ${when.toLocaleDateString("ru", { day: "numeric", month: "long" })}`;
}

function LimitRow({ window: w }: { window: QuotaWindow }) {
  const pct = typeof w.used_percent === "number" ? Math.min(100, Math.round(w.used_percent)) : null;
  const reset = resetText(w.resets_at);
  return (
    <div className="limit">
      <span>{windowLabel(w.label)}</span>
      {pct === null ? (
        <span>{w.detail ?? "нет данных"}</span>
      ) : (
        <>
          <span
            className="gauge"
            role="meter"
            aria-label={windowLabel(w.label)}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={pct}
          >
            <i className={pct >= 80 ? "is-high" : ""} style={{ width: `${pct}%` }} />
          </span>
          <span>{pct}%</span>
        </>
      )}
      {reset && <small>{reset}</small>}
    </div>
  );
}

/** Сколько израсходовано из лимитов подписки. */
export function QuotaLimits({ quota, testId }: { quota: HarnessQuotaInfo; testId?: string }) {
  return (
    <div className="limits" data-testid={testId}>
      {quota.windows.map((w, i) => (
        <LimitRow key={i} window={w} />
      ))}
      {quota.note && <small>{quota.note}</small>}
    </div>
  );
}
