import { useState } from "react";
import { plural, t } from "../../i18n";
import { pickProjectFolder } from "../../api/dialogs";
import type { HarnessKind, RecentProjectSummary } from "../../api/types";
import { isSameOpenProject, useRetrStore } from "../../store/retr";
import { useSettingsStore } from "../../store/settings";
import { formatDay, shortLangCode } from "../../utils/format";
import { HARNESS_PRIMARY_PRESETS, presetForKind } from "../../utils/harnessPresets";
import { folderTitle, sameLanguage, usualTarget } from "../../utils/languages";
import { IconClose, IconFolder, IconSync } from "../common/Icons";
import { LanguagePicker } from "../common/LanguagePicker";
import { ActionMenu, ErrorStrip, ProgressBar, WorkBar } from "../common/parts";

interface HomeStartProps {
  /** Папку держат над окном. */
  dragging: boolean;
  onConnectCli: (kind: HarnessKind) => void;
  onConnectApi: () => void;
}

export function HomeStart({ dragging, onConnectCli, onConnectApi }: HomeStartProps) {
  const preparing = useRetrStore((s) => s.preparing);
  const preparePrompt = useRetrStore((s) => s.preparePrompt);
  const homeError = useRetrStore((s) => s.homeError);
  const recent = useRetrStore((s) => s.recentProjects);
  const hasConnection = useRetrStore((s) => s.endpoints.length + s.harnesses.length > 0);
  const clearHomeError = useRetrStore((s) => s.clearHomeError);
  const prepareProject = useRetrStore((s) => s.prepareProject);
  const firstRun = recent.length === 0 && !hasConnection;

  return (
    <>
      <h1>{t("Начало")}</h1>
      <p className="home-intro">
        {firstRun
          ? t("Откройте игру. Подключить ИИ можно сейчас или позже.")
          : recent.length > 0
            ? t("Откройте игру или вернитесь к проекту.")
            : t("Откройте первую игру.")}
      </p>

      {homeError && (
        <ErrorStrip title={homeError.title} detail={homeError.detail} onClose={clearHomeError}>
          {homeError.retry && (
            <button
              type="button"
              className="btn"
              onClick={() => {
                const { gameRoot, targetLang } = homeError.retry!;
                void prepareProject(gameRoot, targetLang);
              }}
            >
              {t("Повторить")}
            </button>
          )}
        </ErrorStrip>
      )}

      {preparing ? (
        <PreparingCard />
      ) : preparePrompt && !dragging ? (
        <PreparePrompt key={`${preparePrompt.game_root}-${preparePrompt.adding}`} />
      ) : (
        <OpenGame dragging={dragging} />
      )}

      {firstRun ? (
        <FirstConnection onConnectCli={onConnectCli} onConnectApi={onConnectApi} />
      ) : recent.length > 0 ? (
        <section className="recents" aria-label={t("Недавние проекты")}>
          {recent.map((item) => (
            <RecentProject key={`${item.game_root}::${item.target_lang}`} item={item} />
          ))}
        </section>
      ) : (
        <p className="home-empty">{t("Здесь появятся ваши игры.")}</p>
      )}
    </>
  );
}

function OpenGame({ dragging }: { dragging: boolean }) {
  const inspect = useRetrStore((s) => s.inspectFolderForOpen);
  const choose = async () => {
    const folder = await pickProjectFolder();
    if (folder) await inspect(folder);
  };
  return (
    <section className={`home-card open-game bracket ${dragging ? "is-dropping" : ""}`}>
      <div>
        <h2>{dragging ? t("Отпустите папку") : t("Открыть игру")}</h2>
        <p>
          {dragging ? t("ReTR откроет её как проект") : t("Перетащите сюда папку игры на Ren’Py")}
        </p>
      </div>
      {!dragging && (
        <button
          type="button"
          className="btn is-primary is-large"
          onClick={() => void choose()}
          data-testid="home-open-folder"
        >
          {t("Выбрать папку")}
        </button>
      )}
    </section>
  );
}

/** Языки новой игры или ещё один перевод для открытой. */
function PreparePrompt() {
  const prompt = useRetrStore((s) => s.preparePrompt);
  const dismiss = useRetrStore((s) => s.dismissPreparePrompt);
  const startTranslation = useRetrStore((s) => s.startTranslation);
  const openProject = useRetrStore((s) => s.openProject);
  const usual = useSettingsStore((s) => usualTarget(s.settings?.default_tl_language));
  const languages = prompt?.languages ?? [];
  const [target, setTarget] = useState(() =>
    languages.some((l) => sameLanguage(l, usual)) ? "" : usual,
  );
  const [source, setSource] = useState(prompt?.source_lang ?? "");
  if (!prompt) return null;
  const exists = languages.some((l) => l.toLowerCase() === target.toLowerCase());
  return (
    <form
      className="home-card bracket"
      onSubmit={(e) => {
        e.preventDefault();
        if (target) void startTranslation(target, source);
      }}
      data-testid="prepare-prompt"
    >
      <h2>{prompt.adding ? t("Новый язык для {name}", { name: prompt.name }) : prompt.name}</h2>
      {!prompt.adding && languages.length > 0 && (
        <>
          <p>{t("В игре уже есть перевод, но не на ваш язык.")}</p>
          <div className="found-langs">
            {languages.map((lang) => (
              <div key={lang} className="simple-row">
                <span>
                  <strong>{folderTitle(lang)}</strong>
                  <small>
                    <code>game/tl/{lang}</code>
                  </small>
                </span>
                <button
                  type="button"
                  className="btn"
                  onClick={() => void openProject(prompt.game_root, lang)}
                  data-testid={`found-lang-${lang}`}
                >
                  {t("Открыть")}
                </button>
              </div>
            ))}
          </div>
          <h3>{t("Начать новый перевод")}</h3>
        </>
      )}
      <div className="field-pair">
        <div className="field">
          {t("Оригинал")}
          <LanguagePicker
            kind="source"
            label={t("Оригинал")}
            value={source}
            onPick={setSource}
            testId="prepare-source"
          />
        </div>
        <div className="field">
          {t("Перевод")}
          <LanguagePicker
            kind="target"
            label={t("Перевод")}
            value={target}
            existing={languages.map((folder) => ({ folder, percent: null }))}
            onPick={setTarget}
            testId="prepare-target"
          />
        </div>
      </div>
      {target && (
        <p className="prepare-note">
          {exists ? (
            t("Этот перевод уже есть в игре, ReTR откроет его.")
          ) : (
            <>
              {t("Перевод появится в")} <code>game/tl/{target}</code>.{" "}
              {prompt.adding
                ? t("Библия, чаты и история у каждого языка свои.")
                : t("Исходные скрипты не изменятся.")}
            </>
          )}
        </p>
      )}
      <div className="btn-row is-end">
        <button type="button" className="btn is-quiet" onClick={dismiss}>
          {t("Отмена")}
        </button>
        <button type="submit" className="btn is-primary" disabled={!target}>
          {exists ? t("Открыть") : prompt.adding ? t("Добавить") : t("Подготовить")}
        </button>
      </div>
    </form>
  );
}

function PreparingCard() {
  const preparing = useRetrStore((s) => s.preparing);
  const cancelPrepare = useRetrStore((s) => s.cancelPrepare);
  if (!preparing) return null;
  const name = preparing.gameRoot.split(/[\\/]/).filter(Boolean).pop() ?? preparing.gameRoot;
  const percent = preparePercent(preparing);
  return (
    <section className="home-card bracket" data-testid="preparing-card">
      <div className="card-head">
        <h2>
          {t("Готовлю")} {name}
        </h2>
        {percent !== null && <strong className="big-number">{percent}%</strong>}
      </div>
      <WorkBar percent={percent} label={t("Подготовка {name}", { name })} />
      <div className="card-foot">
        <code title={preparing.message ?? undefined}>{preparing.message}</code>
        <button
          type="button"
          className="btn"
          onClick={() => void cancelPrepare()}
          data-testid="prepare-cancel-btn"
        >
          {t("Отменить")}
        </button>
      </div>
    </section>
  );
}

export function preparePercent(p: { done: number; total: number }): number | null {
  return p.total > 0 ? Math.min(100, Math.round((p.done / p.total) * 100)) : null;
}

function RecentProject({ item }: { item: RecentProjectSummary }) {
  const project = useRetrStore((s) => s.project);
  const openProject = useRetrStore((s) => s.openProject);
  const remove = useRetrStore((s) => s.removeRecentProject);
  const openInExplorer = useRetrStore((s) => s.openInExplorer);
  const refreshFromGame = useRetrStore((s) => s.refreshFromGame);

  if (!item.exists) {
    return (
      <div className="recent is-missing">
        <h2>{item.name}</h2>
        <small>
          <span className="is-warning">{t("Папка не найдена")}</span> {item.game_root}
        </small>
        <button
          type="button"
          className="btn is-quiet"
          aria-label={t("Убрать {name} из списка", { name: item.name })}
          onClick={() => void remove(item.game_root)}
        >
          {t("Убрать")}
        </button>
      </div>
    );
  }

  const isOpen = isSameOpenProject(project, item.game_root, item.target_lang);
  // Для открытого проекта счётчики свежее, чем в списке недавних.
  const overview = isOpen ? (project?.overview ?? item.overview) : item.overview;
  const total = overview?.total_entries ?? 0;
  const waiting = overview?.progress.staged ?? 0;
  const percent = total
    ? Math.round(((total - (overview?.untranslated_count ?? 0)) * 100) / total)
    : null;

  return (
    <div className="recent">
      <button
        type="button"
        className="recent-open"
        title={item.game_root}
        onClick={() => void openProject(item.game_root, item.target_lang)}
      >
        <strong>{item.name}</strong>
        <small className={waiting > 0 ? "is-accent" : ""}>
          {waiting > 0
            ? plural(waiting, "ждёт решения|ждут решения|ждут решения")
            : isOpen
              ? t("открыт")
              : formatDay(item.last_opened_at)}
        </small>
        <small className="recent-path">{item.game_root}</small>
        <small>
          {shortLangCode(item.target_lang)}
          {percent !== null && ` ${percent}%`}
        </small>
        {overview && total > 0 && <ProgressBar progress={overview.progress} />}
      </button>
      <ActionMenu
        label={t("Действия: {name}", { name: item.name })}
        items={[
          {
            id: "folder",
            label: t("Открыть папку"),
            icon: <IconFolder size={15} />,
            run: () => void openInExplorer(item.game_root),
          },
          ...(isOpen
            ? [
                {
                  id: "refresh",
                  label: t("Обновить из игры"),
                  icon: <IconSync size={15} />,
                  run: () => void refreshFromGame(),
                },
              ]
            : []),
          {
            id: "remove",
            label: t("Убрать из списка"),
            icon: <IconClose size={15} />,
            separated: true,
            run: () => void remove(item.game_root),
          },
        ]}
      />
    </div>
  );
}

function FirstConnection({
  onConnectCli,
  onConnectApi,
}: Pick<HomeStartProps, "onConnectCli" | "onConnectApi">) {
  const presets = useRetrStore((s) => s.harnessPresets);
  const found = HARNESS_PRIMARY_PRESETS.filter((p) => presetForKind(p.kind, presets).installed);
  return (
    <section className="first-connection" aria-label={t("Подключить ИИ")}>
      <h2>{t("Подключить ИИ")}</h2>
      <p>
        {found.length > 0 ? t("Нашлись на этом компьютере. ") : ""}

        {t("Переводить вручную можно и без ИИ.")}
      </p>
      {found.map((p) => (
        <div className="simple-row" key={p.kind}>
          <strong>{p.default_name}</strong>
          <button
            type="button"
            className="btn"
            aria-label={t("Подключить {default_name}", { default_name: p.default_name })}
            onClick={() => onConnectCli(p.kind)}
            data-testid={`first-connect-${p.kind}`}
          >
            {t("Подключить")}
          </button>
        </div>
      ))}
      <button
        type="button"
        className="btn is-quiet"
        onClick={onConnectApi}
        data-testid="first-connect-api"
      >
        {t("Ключ API или свой сервер")}
      </button>
    </section>
  );
}
