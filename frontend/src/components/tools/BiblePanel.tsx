import { useEffect, useRef, useState } from "react";
import { useSlidingMark } from "../../motion/motion";
import { useRetrStore } from "../../store/retr";
import { MarkdownMessage } from "../agent/MarkdownMessage";
import { SwitchRow } from "../common/parts";

type Tab = "characters" | "glossary" | "rules";

const TABS: ReadonlyArray<{ id: Tab; label: string }> = [
  { id: "characters", label: "Персонажи" },
  { id: "glossary", label: "Глоссарий" },
  { id: "rules", label: "Стиль" },
];

/** Библия под рукой: прочитать, не уходя из чата. Правится она в развёрнутом виде. */
export function BiblePanel() {
  const bible = useRetrStore((s) => s.bible);
  const loadBible = useRetrStore((s) => s.loadBible);
  const openBible = useRetrStore((s) => s.setBibleDrawerOpen);
  const setPolicy = useRetrStore((s) => s.setBibleWritePolicy);
  const buildBible = useRetrStore((s) => s.buildBibleWithAgent);
  const [tab, setTab] = useState<Tab>("characters");
  const [openTag, setOpenTag] = useState<string | null>(null);
  const tabs = useRef<HTMLDivElement>(null);
  useSlidingMark(tabs, '[aria-selected="true"]', tab);
  // В «Редакторе» раскрыт тот, кто говорит в выбранной реплике.
  const speaker = useRetrStore((s) =>
    s.uiMode === "workbench"
      ? (s.entries.find((e) => e.id === s.selectedEntryId)?.speaker_tag ?? null)
      : null,
  );
  useEffect(() => {
    if (speaker) setOpenTag(speaker);
  }, [speaker]);

  useEffect(() => {
    if (!bible) void loadBible();
  }, [bible, loadBible]);

  if (!bible) return null;
  const nameOf = (tag: string) =>
    bible.characters.find((c) => c.tag === tag)?.translated_name || tag;
  const empty =
    bible.characters.length === 0 && bible.glossary.length === 0 && !bible.style_rules_md.trim();

  if (empty) {
    return (
      <div className="tool-empty">
        <p>Здесь будут персонажи, термины и правила перевода. Агент сверяется с ними.</p>
        <button type="button" className="btn" onClick={() => void buildBible()}>
          Собрать с агентом
        </button>
        <button type="button" className="btn is-quiet" onClick={() => openBible(true)}>
          Заполнить вручную
        </button>
      </div>
    );
  }

  return (
    <>
      <div ref={tabs} className="tool-tabs" role="tablist" aria-label="Разделы Библии">
        {TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            role="tab"
            aria-selected={tab === t.id}
            onClick={() => setTab(t.id)}
          >
            {t.label}
          </button>
        ))}
      </div>

      <div className="tab-content" key={tab}>
      {tab === "characters" &&
        (bible.characters.length === 0 ? (
          <p className="tool-note">Персонажей пока нет.</p>
        ) : (
          bible.characters.map((c) => {
            const open = openTag === c.tag;
            const addressing = Object.entries(c.addressing);
            return (
              <section key={c.tag} className={`person ${open ? "is-open" : ""}`}>
                <button
                  type="button"
                  aria-expanded={open}
                  onClick={() => setOpenTag(open ? null : c.tag)}
                >
                  <strong>{c.translated_name || c.original_name || c.tag}</strong>
                  <small>{c.original_name || c.tag}</small>
                </button>
                {open && (
                  <div>
                    <p>{c.speech_style || "Описания речи пока нет."}</p>
                    {addressing.length > 0 && (
                      <dl>
                        {addressing.map(([to, form]) => (
                          <div key={to}>
                            <dt>{nameOf(to)}</dt>
                            <dd>{form}</dd>
                          </div>
                        ))}
                      </dl>
                    )}
                    {c.notes && <p className="is-dim">{c.notes}</p>}
                    <button type="button" className="btn" onClick={() => openBible(true, c.tag)}>
                      Изменить
                    </button>
                  </div>
                )}
              </section>
            );
          })
        ))}

      {tab === "glossary" &&
        (bible.glossary.length === 0 ? (
          <p className="tool-note">Терминов пока нет.</p>
        ) : (
          <ul className="terms">
            {bible.glossary.map((g) => (
              <li key={g.id}>
                <span>{g.target_term}</span>
                <small>{g.source_term}</small>
                {g.forbidden.length > 0 && <small>не «{g.forbidden.join("», «")}»</small>}
              </li>
            ))}
          </ul>
        ))}

      {tab === "rules" &&
        (bible.style_rules_md.trim() ? (
          <div className="tool-rules">
            <MarkdownMessage content={bible.style_rules_md} compact />
          </div>
        ) : (
          <p className="tool-note">Правил пока нет.</p>
        ))}
      </div>

      <SwitchRow
        title="Агент может дополнять"
        checked={bible.write_policy === "checkpoint"}
        onChange={(on) => void setPolicy(on ? "checkpoint" : "read_only")}
        testId="bible-policy-switch"
      />
    </>
  );
}
