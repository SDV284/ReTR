import { t } from "../../i18n";
import type { Settings } from "../../api/types";
import { useSettingsStore } from "../../store/settings";
import { usualTarget } from "../../utils/languages";
import { LanguagePicker } from "../common/LanguagePicker";
import { Row, SwitchRow } from "../common/parts";

export function TranslationSection({ settings }: { settings: Settings }) {
  const setPatch = useSettingsStore((s) => s.setPatch);
  return (
    <>
      <h1>{t("Перевод и файлы")}</h1>
      <p className="home-intro">{t("Язык новых проектов и запись перевода в папку игры.")}</p>
      <Row title={t("На какой язык вы переводите")} hint={t("ReTR предложит его для новых игр")}>
        <LanguagePicker
          kind="target"
          label={t("На какой язык вы переводите")}
          value={usualTarget(settings.default_tl_language)}
          onPick={(lang) => void setPatch({ default_tl_language: lang })}
          testId="default-lang"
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
