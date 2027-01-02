import { type Msg, msg, t } from "../../i18n";
import type { Settings } from "../../api/types";
import { useSettingsStore } from "../../store/settings";
import { normalizeTheme, type Theme, THEMES } from "../../theme";
import { isExplicitLogoVariant, LOGO_VARIANTS } from "../brand/RetrLogo";
import { Wordmark } from "../brand/Wordmark";
import { Row, Segmented, SwitchRow } from "../common/parts";

export const THEME_NAMES: Record<Theme, string | Msg> = {
  carbon: "Carbon",
  index: "Index",
  obsidian: "Obsidian",
  system: msg("Системная"),
};

export function AppearanceSection({ settings }: { settings: Settings }) {
  const setPatch = useSettingsStore((s) => s.setPatch);
  const selected = normalizeTheme(settings.theme);
  const leftOriginal = settings.editor_original === "left";
  return (
    <>
      <h1>{t("Интерфейс")}</h1>
      <p className="home-intro">{t("Изменения применяются сразу.")}</p>
      <div className="theme-cards" role="group" aria-label={t("Цветовая схема")}>
        {THEMES.map((id) => (
          <button
            type="button"
            key={id}
            aria-pressed={selected === id}
            onClick={() => void setPatch({ theme: id })}
            data-testid={`theme-opt-${id}`}
          >
            <span className={`theme-sample is-${id}`} aria-hidden="true">
              <Wordmark />
            </span>
            {t(THEME_NAMES[id])}
          </button>
        ))}
      </div>
      <Row title={t("Плотность")}>
        <Segmented
          label={t("Плотность")}
          options={[
            { id: "comfortable", label: t("Обычная") },
            { id: "compact", label: t("Компактная") },
          ]}
          value={settings.ui_density === "compact" ? "compact" : "comfortable"}
          onChange={(id) => void setPatch({ ui_density: id })}
          testId={(id) => `density-opt-${id}`}
        />
      </Row>
      <Row title={t("Оригинал в «Редакторе»")}>
        <Segmented
          label={t("Оригинал в «Редакторе»")}
          options={[
            { id: "axis", label: t("К оси") },
            { id: "left", label: t("По левому краю") },
          ]}
          value={leftOriginal ? "left" : "axis"}
          onChange={(id) => void setPatch({ editor_original: id })}
          testId={(id) => `editor-original-${id}`}
        />
      </Row>
      {leftOriginal && (
        <Row title={t("Ось в «Редакторе»")}>
          <Segmented
            label={t("Ось в «Редакторе»")}
            options={[
              { id: "left", label: t("Слева") },
              { id: "middle", label: t("Посередине") },
            ]}
            value={settings.editor_axis === "middle" ? "middle" : "left"}
            onChange={(id) => void setPatch({ editor_axis: id })}
            testId={(id) => `editor-axis-${id}`}
          />
        </Row>
      )}
      <SwitchRow
        title={t("Анимации")}
        checked={settings.ui_animations !== false}
        onChange={(v) => void setPatch({ ui_animations: v })}
        testId="settings-motion"
      />
      <Row title={t("Язык интерфейса")}>
        <select
          className="input"
          aria-label={t("Язык интерфейса")}
          value={settings.ui_language}
          onChange={(e) => void setPatch({ ui_language: e.target.value })}
        >
          <option value="system">{t("Системный")}</option>
          <option value="ru">{t("Русский")}</option>
          <option value="en">English</option>
        </select>
      </Row>
      <Row title={t("Значок приложения")}>
        <select
          className="input"
          aria-label={t("Значок приложения")}
          value={isExplicitLogoVariant(settings.logo_variant) ? settings.logo_variant : "auto"}
          onChange={(e) => void setPatch({ logo_variant: e.target.value })}
          data-testid="logo-select"
        >
          <option value="auto">{t("По цветовой схеме")}</option>
          {LOGO_VARIANTS.map((v) => (
            <option key={v.id} value={v.id}>
              {v.label}
            </option>
          ))}
        </select>
      </Row>
    </>
  );
}
