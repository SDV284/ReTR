import { plural, t, uiLanguage } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { HarnessQuotaInfo, QuotaWindow } from "../../api/types";

function windowLabel(label: string): string {
  const m = label.trim().match(/^(\d+)\s*([чд])/i);
  if (!m) return tb(label);
  const n = Number(m[1]);
  if (m[2].toLowerCase() === "ч") return plural(n, "час|часа|часов");
  return n === 7 ? t("Неделя") : plural(n, "день|дня|дней");
}

/** «обновится в 23:40», «обновится завтра в 00:40», «обновится в понедельник», «обновится 3 января». */
export function resetText(at: number | null | undefined, now = new Date()): string | null {
  if (!at || at * 1000 <= now.getTime()) return null;
  const when = new Date(at * 1000);
  const days = (at * 1000 - now.getTime()) / 86_400_000;
  const time = when.toLocaleTimeString(uiLanguage(), { hour: "2-digit", minute: "2-digit" });
  if (when.toDateString() === now.toDateString()) return t("обновится в {time}", { time });
  const tomorrow = new Date(now);
  tomorrow.setDate(now.getDate() + 1);
  if (when.toDateString() === tomorrow.toDateString())
    return t("обновится завтра в {time}", { time });
  if (days < 6) {
    const NAMES = [
      t("в воскресенье"),
      t("в понедельник"),
      t("во вторник"),
      t("в среду"),
      t("в четверг"),
      t("в пятницу"),
      t("в субботу"),
    ];
    return t("обновится {day}", { day: NAMES[when.getDay()] });
  }
  return t("обновится {date}", {
    date: when.toLocaleDateString(uiLanguage(), { day: "numeric", month: "long" }),
  });
}

function LimitRow({ window: w }: { window: QuotaWindow }) {
  const pct = typeof w.used_percent === "number" ? Math.min(100, Math.round(w.used_percent)) : null;
  const reset = resetText(w.resets_at);
  return (
    <div className="limit">
      <span>{windowLabel(w.label)}</span>
      {pct === null ? (
        <span>{w.detail ? tb(w.detail) : t("нет данных")}</span>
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
      {quota.note && <small>{tb(quota.note)}</small>}
    </div>
  );
}
