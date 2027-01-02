import { useEffect, useMemo, useState } from "react";
import { t } from "../../i18n";
import type { LineProgress, SceneSummary } from "../../api/types";
import { useRetrStore } from "../../store/retr";

/** Состояние метки одним знаком: важнее то, что требует внимания. */
function sceneState(p: LineProgress): "staged" | "empty" | "draft" | "approved" {
  if (p.staged > 0) return "staged";
  if (p.untranslated > 0) return "empty";
  return p.draft > 0 ? "draft" : "approved";
}

function sceneText(scene: SceneSummary): string {
  const p = scene.progress;
  const parts = [
    p.approved > 0 && t("утверждено {approved}", { approved: p.approved }),
    p.draft > 0 && t("черновики {draft}", { draft: p.draft }),
    p.staged > 0 && t("ждут решения {staged}", { staged: p.staged }),
    p.untranslated > 0 && t("без перевода {untranslated}", { untranslated: p.untranslated }),
    scene.qa_issue_count > 0 &&
      t("замечания {qa_issue_count}", { qa_issue_count: scene.qa_issue_count }),
  ].filter(Boolean);
  return `${scene.scene_label ?? t("Вне меток")}: ${parts.join(", ") || t("реплик нет")}`;
}

/** Весь проект клетками: одна клетка соответствует одной метке Ren'Py. */
export function MapPanel() {
  const files = useRetrStore((s) => s.project?.files);
  const scenes = useRetrStore((s) => s.scenes);
  const overview = useRetrStore((s) => s.project?.overview);
  const loadScenes = useRetrStore((s) => s.loadScenes);
  const selectFile = useRetrStore((s) => s.selectFile);
  const setUiMode = useRetrStore((s) => s.setUiMode);
  const [hint, setHint] = useState<string | null>(null);

  // Любое решение по репликам меняет сводку проекта, вместе с ней обновляем и карту.
  useEffect(() => {
    void loadScenes();
  }, [overview, loadScenes]);

  const byFile = useMemo(() => {
    const map = new Map<number, SceneSummary[]>();
    for (const sc of scenes) {
      const list = map.get(sc.file_id);
      if (list) list.push(sc);
      else map.set(sc.file_id, [sc]);
    }
    return map;
  }, [scenes]);

  const open = async (scene: SceneSummary) => {
    setUiMode("workbench");
    await selectFile(scene.file_id, scene.scene_label);
  };

  return (
    <div className="map">
      {(files ?? []).map((f) => {
        const list = byFile.get(f.id) ?? [];
        if (list.length === 0) return null;
        const done = f.progress.approved + f.progress.draft + f.progress.staged;
        const pct = f.total_entries > 0 ? Math.floor((done / f.total_entries) * 100) : 100;
        return (
          <section key={f.id}>
            <header>
              <span title={f.rel_tl_path}>{f.rel_tl_path}</span>
              <span>{pct}%</span>
            </header>
            <div className="map-cells">
              {list.map((sc, i) => {
                const text = sceneText(sc);
                return (
                  <button
                    key={`${sc.scene_label ?? ""}-${i}`}
                    type="button"
                    aria-label={text}
                    onMouseEnter={() => setHint(text)}
                    onMouseLeave={() => setHint(null)}
                    onFocus={() => setHint(text)}
                    onBlur={() => setHint(null)}
                    onClick={() => void open(sc)}
                  >
                    <i className={`state-mark is-${sceneState(sc.progress)}`} />
                    {sc.qa_issue_count > 0 && <b />}
                  </button>
                );
              })}
            </div>
          </section>
        );
      })}
      <p className="map-hint">{hint ?? t("Клетка: одна метка. Точка: есть замечания.")}</p>
    </div>
  );
}
