import { useState } from "react";
import { t } from "../../i18n";
import type { Settings } from "../../api/types";
import { useSettingsStore } from "../../store/settings";
import { Row, SwitchRow } from "../common/parts";

export function TranslationSection({ settings }: { settings: Settings }) {
  const setPatch = useSettingsStore((s) => s.setPatch);
  const [lang, setLang] = useState(settings.default_tl_language);
  return (
    <>
      <h1>{t("Перевод и файлы")}</h1>
      <p className="home-intro">{t("Язык новых проектов и запись перевода в папку игры.")}</p>
      <Row title={t("Язык по умолчанию")} hint={t("Название папки в game/tl/")}>
        <input
          className="input"
          style={{ width: 130 }}
          aria-label={t("Папка языка")}
          value={lang}
          onChange={(e) => setLang(e.target.value)}
          onBlur={() => {
            const v = lang.trim() || "russian";
            setLang(v);
            if (v !== settings.default_tl_language) void setPatch({ default_tl_language: v });
          }}
        />
      </Row>
      <SwitchRow
        title={t("Записывать принятые правки сразу")}
        hint={t("Иначе файлы меняются только по кнопке «Записать в игру»")}
        checked={settings.auto_export_on_merge}
        onChange={(v) => void setPatch({ auto_export_on_merge: v })}
      />
    </>
  );
}
