import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { type Msg, msg, plural, t } from "../../i18n";
import { folderTitle, usualTarget } from "../../utils/languages";
import { listenFolderDrag } from "../../api/dragDrop";
import { api } from "../../api/ipc";
import type { AboutOk, HarnessKind } from "../../api/types";
import { playIntro } from "../../motion/intro";
import { useSlidingMark } from "../../motion/motion";
import { type SettingsTab, useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { normalizeTheme } from "../../theme";
import { useUpdateStore } from "../../updates";
import { Wordmark } from "../brand/Wordmark";
import { AboutSection } from "./AboutSection";
import { AgentSection } from "./AgentSection";
import { AppearanceSection, THEME_NAMES } from "./AppearanceSection";
import { type ConnectionsIntent, Connections } from "./Connections";
import { addCliProfile } from "./connectionActions";
import { HomeStart, preparePercent } from "./HomeStart";
import { TranslationSection } from "./TranslationSection";

type Section = "start" | SettingsTab;

const SECTIONS: ReadonlyArray<{ id: Section; title: Msg; icon: string }> = [
  { id: "start", title: msg("Начало"), icon: "M2 7.5 8 2.5l6 5v6H2zM6.5 13.5v-4h3v4" },
  {
    id: "connections",
    title: msg("Подключения"),
    icon: "M6.5 9.5l3-3M7 4.5 8.8 2.7a3.2 3.2 0 0 1 4.5 4.5L11.500 9M9 11.500l-1.800 1.800a3.200 3.200 0 0 1-4.500-4.500L4.500 7",
  },
  {
    id: "project",
    title: msg("Перевод и файлы"),
    icon: "M2 4h7M5.500 2.500V4M3 10.500C6 9 7.500 6.500 7.800 4M3.500 6c1 2 2.500 3.500 4.500 4.300M8.500 13.500 11.300 7h.4l2.800 6.500M9.500 11.500h4",
  },
  {
    id: "agent",
    title: msg("Поведение агента"),
    icon: "M2 3h12v10H2zM4.500 6l2 2-2 2M8.500 10.500h3",
  },
  { id: "appearance", title: msg("Интерфейс"), icon: "M2 3h12v8H2zM5.500 13.500h5M8 11v2.500" },
  {
    id: "about",
    title: msg("О приложении"),
    icon: "M8 2a6 6 0 1 0 0 12A6 6 0 0 0 8 2zM8 7.300v3.700M8 4.800v.9",
  },
];

/** «Главная»: начало работы и настройки в одном экране. */
export function HomePage() {
  const settingsOpen = useRetrStore((s) => s.settingsOpen);
  const settingsTab = useRetrStore((s) => s.settingsTab);
  const setSettingsOpen = useRetrStore((s) => s.setSettingsOpen);
  const openStartScreen = useRetrStore((s) => s.openStartScreen);
  const settings = useSettingsStore((s) => s.settings);
  const section: Section = settingsOpen ? settingsTab : "start";
  const status = useSectionStatus();

  const root = useRef<HTMLElement>(null);
  const nav = useRef<HTMLElement>(null);
  useSlidingMark(nav, "[aria-current]", section, { axis: "y", pseudo: "::before" });
  const ready = settings !== null;
  useLayoutEffect(() => {
    if (ready) playIntro(root.current);
  }, [ready]);

  const [about, setAbout] = useState<AboutOk | null>(null);
  const [intent, setIntent] = useState<ConnectionsIntent | null>(null);
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    void Promise.resolve(api.appAbout())
      .then((res) => setAbout(res ?? null))
      .catch(() => {});
  }, []);

  useEffect(() => {
    const canDrop = () =>
      !useRetrStore.getState().preparing && !document.querySelector('[aria-modal="true"]');
    return listenFolderDrag({
      onEnter: () => {
        if (!canDrop()) return;
        useRetrStore.getState().openStartScreen();
        setDragging(true);
      },
      onLeave: () => setDragging(false),
      onDrop: (path) => {
        setDragging(false);
        if (canDrop()) void useRetrStore.getState().inspectFolderForOpen(path);
      },
    });
  }, []);

  const connectCli = async (kind: HarnessKind) => {
    const added = await addCliProfile(kind);
    if (!added) return;
    setIntent({ loginId: added.needsLogin ? added.id : null });
    setSettingsOpen(true, "connections");
  };

  return (
    <main ref={root} className="home" data-testid="start-page">
      <div className="home-side">
        <div className="home-logo">
          <i />
          <i />
          <i />
          <i />
          <Wordmark />
        </div>
        <p className="home-tagline">{t("Среда перевода визуальных новелл")}</p>
        <nav ref={nav} className="home-nav" aria-label={t("Разделы")}>
          {SECTIONS.map(({ id, title, icon }) => (
            <button
              key={id}
              type="button"
              aria-current={section === id ? "page" : undefined}
              onClick={() => (id === "start" ? openStartScreen() : setSettingsOpen(true, id))}
              data-testid={`settings-tab-${id}`}
            >
              <svg viewBox="0 0 16 16" width={18} height={18} aria-hidden="true">
                <path d={icon} />
              </svg>
              <strong>{t(title)}</strong>
              <small className={status[id].accent ? "is-accent" : ""}>{status[id].text}</small>
            </button>
          ))}
        </nav>
      </div>
      <div className="home-pane" key={section}>
        <div className="home-section">
          {section === "start" && (
            <HomeStart
              dragging={dragging}
              onConnectCli={(kind) => void connectCli(kind)}
              onConnectApi={() => {
                setIntent({ add: "api" });
                setSettingsOpen(true, "connections");
              }}
            />
          )}
          {section === "connections" && (
            <Connections intent={intent} onIntentUsed={() => setIntent(null)} />
          )}
          {settings && section === "project" && <TranslationSection settings={settings} />}
          {settings && section === "agent" && <AgentSection settings={settings} />}
          {settings && section === "appearance" && <AppearanceSection settings={settings} />}
          {settings && section === "about" && <AboutSection about={about} settings={settings} />}
        </div>
      </div>
    </main>
  );
}

/** Короткие подписи справа от разделов. */
function useSectionStatus(): Record<Section, { text: string; accent?: boolean }> {
  const settings = useSettingsStore((s) => s.settings);
  const preparing = useRetrStore((s) => s.preparing);
  const recentCount = useRetrStore((s) => s.recentProjects.length);
  const harnesses = useRetrStore((s) => s.harnesses);
  const endpoints = useRetrStore((s) => s.endpoints);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const update = useUpdateStore((s) => s.available);

  const percent = preparing ? preparePercent(preparing) : null;
  const active =
    harnesses.find((h) => h.id === activeHarnessId) ??
    endpoints.find((e) => e.id === activeEndpointId) ??
    endpoints[0];
  const turns = settings?.agent_max_tool_turns ?? 200;
  return {
    start: {
      text: preparing
        ? t("подготовка{rest}", { rest: percent === null ? "" : ` ${percent}%` })
        : recentCount > 0
          ? plural(recentCount, "проект|проекта|проектов")
          : t("нет проектов"),
    },
    connections: { text: active?.name ?? t("не выбрано") },
    project: { text: folderTitle(usualTarget(settings?.default_tl_language)) },
    agent: {
      text: turns > 0 ? plural(turns, "шаг|шага|шагов") : t("без ограничения"),
    },
    appearance: { text: t(THEME_NAMES[normalizeTheme(settings?.theme)]) },
    about: update ? { text: t("есть обновление"), accent: true } : { text: "" },
  };
}
