import { useState } from "react";
import { t, uiLanguage } from "../../i18n";
import { tb } from "../../i18n/backend";
import { useRetrStore } from "../../store/retr";
import { formatDay } from "../../utils/format";

function when(seconds: number): string {
  const d = new Date(seconds * 1000);
  const time = d.toLocaleTimeString(uiLanguage(), { hour: "2-digit", minute: "2-digit" });
  return d.toDateString() === new Date().toDateString() ? time : `${formatDay(seconds)}, ${time}`;
}

/** Точки отката: приём предложений, правки Библии и правил проверки. */
export function HistoryPanel() {
  const points = useRetrStore((s) => s.project?.checkpoints) ?? [];
  const rollback = useRetrStore((s) => s.rollbackCheckpoint);
  const [openId, setOpenId] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  if (points.length === 0) {
    return (
      <p className="tool-note">
        {t("Здесь появятся принятые предложения и правки Библии. Каждую можно вернуть.")}
      </p>
    );
  }
  return points.map((p) => (
    <section key={p.id} className={`issue ${openId === p.id ? "is-open" : ""}`}>
      <button
        type="button"
        aria-expanded={openId === p.id}
        onClick={() => setOpenId((id) => (id === p.id ? null : p.id))}
      >
        <small>{when(p.created_at)}</small>
        <span>{tb(p.label)}</span>
        <small>
          {p.kind === "bible" ? t("Библия") : t("реплик")}: {p.items_count}
        </small>
      </button>
      {openId === p.id && (
        <div>
          <button
            type="button"
            className="btn"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              await rollback(p.id);
              setBusy(false);
            }}
            data-testid={`cp-rollback-${p.id}`}
          >
            {t("Вернуть как было")}
          </button>
        </div>
      )}
    </section>
  ));
}
