import { type ReactNode, useEffect, useRef, useState } from "react";
import { type Msg, msg, t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { ApiEndpointInfo, HarnessDetectedInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { useUiStore } from "../../store/ui";
import { buildModelOptions, isLocalEndpointUrl } from "../../utils/endpointModels";
import { localizeProbeError } from "../../utils/errors";
import {
  HARNESS_STATIC_PRESETS,
  inferHarnessKind,
  presetForKind,
} from "../../utils/harnessPresets";
import { useModelLabel } from "../agent/useModelLabel";
import { ActionMenu, type MenuItem } from "../common/parts";
import { QuotaLimits } from "../common/QuotaLimits";
import { ApiForm } from "./ApiForm";
import { CliForm } from "./CliForm";
import { CliLogin } from "./CliLogin";
import { confirmDeleteApiKey, confirmRemoval } from "./confirm";
import { addCliProfile, needsLogin } from "./connectionActions";
import { ModelList } from "./ModelList";

type NewKind = "api" | "local" | "cli";

/** С чем открыть раздел: сразу показать вход в программу или форму нового подключения. */
export interface ConnectionsIntent {
  loginId?: string | null;
  add?: NewKind;
}

type Panel = { id: string; view: "login" | "models" | "edit" } | null;

const NEW_KINDS: ReadonlyArray<{ id: NewKind; title: Msg; hint: string; icon: string }> = [
  {
    id: "api",
    title: msg("По ключу API"),
    hint: "Gemini, OpenRouter, Anthropic",
    icon: "M10.5 2a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7zM8 8l-5.500 5.500M4.500 11.500l2 2",
  },
  {
    id: "local",
    title: msg("Локально"),
    hint: "Ollama, LM Studio",
    icon: "M2 2.500h12v4.500H2zM2 9h12v4.500H2zM4.500 4.800h1M4.500 11.300h1",
  },
  {
    id: "cli",
    title: msg("Программа"),
    hint: "Codex, Claude Code, OpenCode",
    icon: "M2 3h12v10H2zM4.500 6l2 2-2 2M8.500 10.500h3",
  },
];

function formatContext(limit: number | null | undefined): string | null {
  if (!limit || limit <= 0) return null;
  if (limit >= 1_000_000) return `${Number((limit / 1_000_000).toFixed(1))}M`;
  return `${Math.round(limit / 1000)}k`;
}

export function Connections({
  intent,
  onIntentUsed,
}: {
  intent?: ConnectionsIntent | null;
  onIntentUsed?: () => void;
}) {
  const endpoints = useRetrStore((s) => s.endpoints);
  const harnesses = useRetrStore((s) => s.harnesses);
  const activeEndpointId = useRetrStore((s) => s.activeEndpointId);
  const activeHarnessId = useRetrStore((s) => s.activeHarnessId);
  // Идущий вход виден и после возвращения на экран.
  const [panel, setPanel] = useState<Panel>(() => {
    const running = Object.entries(useRetrStore.getState().harnessAuthState).find(
      ([, a]) => a?.running,
    )?.[0];
    const id = intent?.loginId ?? running;
    return id ? { id, view: "login" } : null;
  });
  const [adding, setAdding] = useState<NewKind | null>(
    intent?.add ?? (endpoints.length + harnesses.length === 0 ? "api" : null),
  );
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    onIntentUsed?.();
    // Намерение нужно только при открытии раздела.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const loadQuotas = useRetrStore((s) => s.loadHarnessQuotas);
  const hasPrograms = harnesses.some((h) => h.installed);
  useEffect(() => {
    if (hasPrograms) void loadQuotas();
  }, [hasPrograms, loadQuotas]);

  useEffect(() => {
    panelRef.current?.scrollIntoView?.({ block: "nearest" });
  }, [panel?.id, panel?.view]);

  const open = (id: string, view: NonNullable<Panel>["view"]) =>
    setPanel((p) => (p?.id === id && p.view === view ? null : { id, view }));
  const close = () => setPanel(null);
  const viewFor = (id: string) => (panel?.id === id ? panel.view : null);

  return (
    <>
      <h1>{t("Подключения")}</h1>
      <p className="home-intro">
        {t("Куда отправлять текст для перевода. Переводить вручную можно и без них.")}
      </p>
      {endpoints.length + harnesses.length > 0 && (
        <div className="connections" role="group" aria-label={t("Подключение")}>
          {endpoints.map((ep) => (
            <EndpointItem
              key={ep.id}
              endpoint={ep}
              active={!activeHarnessId && ep.id === (activeEndpointId ?? endpoints[0]?.id)}
              view={viewFor(ep.id)}
              panelRef={panelRef}
              onOpen={open}
              onClose={close}
            />
          ))}
          {harnesses.map((h) => (
            <HarnessItem
              key={h.id}
              harness={h}
              active={activeHarnessId === h.id}
              view={viewFor(h.id)}
              panelRef={panelRef}
              onOpen={open}
              onClose={close}
            />
          ))}
        </div>
      )}
      <section className="new-connection">
        <h2>{t("Новое подключение")}</h2>
        <div className="kind-buttons">
          {NEW_KINDS.map((k) => (
            <button
              key={k.id}
              type="button"
              aria-pressed={adding === k.id}
              onClick={() => setAdding((cur) => (cur === k.id ? null : k.id))}
              data-testid={`new-connection-${k.id}`}
            >
              <svg viewBox="0 0 16 16" width={18} height={18} aria-hidden="true">
                <path d={k.icon} />
              </svg>
              <strong>{t(k.title)}</strong>
              <small>{k.hint}</small>
            </button>
          ))}
        </div>
        {(adding === "api" || adding === "local") && (
          <ApiForm key={adding} local={adding === "local"} onClose={() => setAdding(null)} />
        )}
        {adding === "cli" && (
          <CliPrograms
            onAdded={(added) => {
              setAdding(null);
              if (added.needsLogin) setPanel({ id: added.id, view: "login" });
            }}
          />
        )}
      </section>
    </>
  );
}

interface ItemProps {
  active: boolean;
  view: "login" | "models" | "edit" | null;
  panelRef: React.RefObject<HTMLDivElement>;
  onOpen: (id: string, view: "login" | "models" | "edit") => void;
  onClose: () => void;
}

function ConnectionRow({
  name,
  detail,
  note,
  noteTitle,
  warning,
  active,
  disabled,
  selectTestId,
  onSelect,
  menu,
  menuTestId,
  limits,
}: {
  name: string;
  detail: string;
  note: string;
  noteTitle?: string;
  warning?: boolean;
  active: boolean;
  disabled?: boolean;
  selectTestId: string;
  onSelect: () => void;
  menu: MenuItem[];
  menuTestId: string;
  limits?: ReactNode;
}) {
  return (
    <div className="connection-row">
      <button
        type="button"
        aria-pressed={active}
        disabled={disabled}
        onClick={onSelect}
        data-testid={selectTestId}
      >
        <i className="pick-mark" />
        <span className="connection-name">
          <strong title={name}>{name}</strong>
          <small title={detail}>{detail}</small>
        </span>
        <small className={warning ? "is-warning" : ""} title={noteTitle}>
          {note}
        </small>
      </button>
      <ActionMenu label={t("Действия: {name}", { name })} items={menu} testId={menuTestId} />
      {limits}
    </div>
  );
}

function EndpointItem({
  endpoint: ep,
  active,
  view,
  panelRef,
  onOpen,
  onClose,
}: ItemProps & { endpoint: ApiEndpointInfo }) {
  const models = useRetrStore((s) => s.endpointModels[ep.id]);
  const limits = useRetrStore((s) => s.endpointModelLimits[ep.id]);
  const loading = useRetrStore((s) => Boolean(s.endpointModelsLoading[ep.id]));
  const error = useRetrStore((s) => s.endpointModelsError[ep.id]);
  const setActive = useRetrStore((s) => s.setActiveEndpoint);
  const fetchModels = useRetrStore((s) => s.fetchEndpointModels);
  const setDefaultModel = useRetrStore((s) => s.setEndpointDefaultModel);
  const deleteKey = useRetrStore((s) => s.deleteEndpointKey);
  const deleteEndpoint = useRetrStore((s) => s.deleteEndpoint);

  const local = isLocalEndpointUrl(ep.base_url);
  const context = formatContext(ep.context_limit ?? limits?.[ep.default_model]);
  const noKey = !local && !ep.key_present;
  const showModels = () => {
    onOpen(ep.id, "models");
    if (view !== "models") void fetchModels(ep.id, { silent: true });
  };

  return (
    <div className="connection-item" data-testid={`endpoint-card-${ep.id}`}>
      <ConnectionRow
        name={ep.name}
        detail={[ep.default_model, context && t("контекст {context}", { context })]
          .filter(Boolean)
          .join(", ")}
        note={noKey ? t("нет ключа") : active ? t("выбрано") : local ? t("сервер") : "API"}
        warning={noKey}
        active={active}
        selectTestId={`endpoint-activate-${ep.id}`}
        onSelect={() => void setActive(ep.id)}
        menuTestId={`endpoint-menu-${ep.id}`}
        menu={[
          { id: "models", label: t("Выбрать модель"), run: showModels },
          { id: "check", label: t("Проверить связь"), run: () => void fetchModels(ep.id) },
          { id: "edit", label: t("Изменить"), run: () => onOpen(ep.id, "edit") },
          ...(ep.key_present
            ? [
                {
                  id: "delete-key",
                  label: t("Удалить ключ"),
                  separated: true,
                  run: async () => {
                    if (await confirmDeleteApiKey(ep.name)) await deleteKey(ep.id);
                  },
                },
              ]
            : []),
          {
            id: "delete",
            label: t("Удалить подключение"),
            danger: true,
            separated: !ep.key_present,
            run: async () => {
              if (await confirmRemoval(ep.name, "api")) await deleteEndpoint(ep.id);
            },
          },
        ]}
      />
      {view && (
        <div ref={panelRef}>
          {view === "models" && (
            <ModelList
              testId={`endpoint-models-panel-${ep.id}`}
              options={buildModelOptions(ep.protocol, models, ep.default_model).map((m) => ({
                id: m,
                label: m,
                hint: formatContext(limits?.[m]),
                selected: m === ep.default_model,
              }))}
              loading={loading}
              error={error ? localizeProbeError(error) : null}
              emptyText={t("Сервер не вернул список моделей.")}
              onPick={(id) => {
                void setDefaultModel(ep.id, id);
                onClose();
              }}
              onRefresh={() => void fetchModels(ep.id)}
              onClose={onClose}
            />
          )}
          {view === "edit" && <ApiForm local={local} editing={ep} onClose={onClose} />}
        </div>
      )}
    </div>
  );
}

function HarnessItem({
  harness: h,
  active,
  view,
  panelRef,
  onOpen,
  onClose,
}: ItemProps & { harness: HarnessDetectedInfo }) {
  const modelLabel = useModelLabel();
  const models = useRetrStore((s) => s.harnessModels[h.id]);
  const loading = useRetrStore((s) => Boolean(s.harnessModelsLoading[h.id]));
  const error = useRetrStore((s) => s.harnessModelsError[h.id]);
  const setActive = useRetrStore((s) => s.setActiveHarness);
  const fetchModels = useRetrStore((s) => s.fetchHarnessModels);
  const setDefaultModel = useRetrStore((s) => s.setHarnessDefaultModel);
  const checkAuth = useRetrStore((s) => s.checkHarnessAuth);
  const logout = useRetrStore((s) => s.logoutHarness);
  const deleteHarness = useRetrStore((s) => s.deleteHarness);

  const quota = useRetrStore((s) => s.harnessQuotas.find((q) => q.harness_id === h.id));

  const kind = inferHarnessKind(h);
  const preset = presetForKind(kind);
  const login = needsLogin(h);
  const signedIn = h.auth_status === "authenticated";
  const outdated = h.version_warning ? tb(h.version_warning) : undefined;
  const detail = h.installed
    ? [h.default_model ? modelLabel(h.default_model, h.id) : t("модель программы"), h.auth_account]
        .filter(Boolean)
        .join(", ")
    : t("Установка: {install_hint}", {
        install_hint: h.install_hint ? tb(h.install_hint) : t(preset.install_hint),
      });

  const menu: MenuItem[] = [
    ...(h.installed && h.supports_model_listing
      ? [
          {
            id: "models",
            label: t("Выбрать модель"),
            run: () => {
              onOpen(h.id, "models");
              if (view !== "models") void fetchModels(h.id);
            },
          },
        ]
      : []),
    { id: "edit", label: t("Изменить"), run: () => onOpen(h.id, "edit") },
    ...(h.installed
      ? [
          {
            id: "login",
            label: signedIn ? t("Сменить аккаунт") : t("Войти"),
            separated: true,
            run: () => onOpen(h.id, "login"),
          },
          {
            id: "check-auth",
            label: t("Проверить вход"),
            run: async () => {
              const auth = await checkAuth(h.id);
              if (!auth) return;
              const ok = auth.status === "authenticated";
              useUiStore.getState().pushToast(
                "info",
                ok
                  ? t("{name}: вход выполнен{rest}", {
                      name: h.name,
                      rest: auth.account ? `, ${auth.account}` : "",
                    })
                  : t("{name}: аккаунт не подключён", { name: h.name }),
              );
            },
          },
        ]
      : []),
    ...(signedIn
      ? [{ id: "logout", label: t("Выйти из аккаунта"), run: () => void logout(h.id) }]
      : []),
    {
      id: "delete",
      label: t("Удалить подключение"),
      danger: true,
      separated: true,
      run: async () => {
        if (await confirmRemoval(h.name, "cli")) await deleteHarness(h.id, true);
      },
    },
  ];

  return (
    <div
      className={`connection-item ${h.installed ? "" : "unavailable"}`}
      data-testid={`harness-card-${h.id}`}
    >
      <ConnectionRow
        name={h.name}
        detail={detail}
        note={
          !h.installed
            ? t("не установлена")
            : login
              ? t("нужен вход")
              : outdated
                ? t("старая версия")
                : active
                  ? t("выбрано")
                  : t("программа")
        }
        noteTitle={outdated}
        warning={login || !h.installed || Boolean(outdated)}
        active={active}
        disabled={!h.installed}
        selectTestId={`harness-activate-${h.id}`}
        onSelect={() => (login ? onOpen(h.id, "login") : void setActive(h.id))}
        menuTestId={`harness-menu-${h.id}`}
        limits={quota && <QuotaLimits quota={quota} testId={`connection-quota-${h.id}`} />}
        menu={menu}
      />
      {view && (
        <div ref={panelRef}>
          {view === "login" && <CliLogin harness={h} onClose={onClose} />}
          {view === "edit" && <CliForm harness={h} onClose={onClose} />}
          {view === "models" && (
            <ModelList
              testId={`harness-models-panel-${h.id}`}
              options={(models ?? []).map((m) => {
                const levels = m.reasoning_levels ?? [];
                const pickId =
                  levels.find((r) => r.value === m.default_reasoning && r.model_id_override)
                    ?.model_id_override ??
                  levels.find((r) => r.model_id_override)?.model_id_override ??
                  m.id;
                return {
                  id: pickId,
                  label: m.display_name || m.id,
                  hint: m.badge,
                  disabled: Boolean(m.disabled),
                  title: m.disabled ? t("{id}: недоступна на вашем тарифе", { id: m.id }) : m.id,
                  selected:
                    m.id === h.default_model ||
                    levels.some((r) => r.model_id_override === h.default_model),
                };
              })}
              loading={loading}
              error={error}
              emptyText={
                login ? t("Сначала войдите в аккаунт.") : t("Программа не вернула список моделей.")
              }
              onPick={(id) => {
                void setDefaultModel(h.id, id);
                onClose();
              }}
              onRefresh={() => void fetchModels(h.id)}
              onClose={onClose}
            />
          )}
        </div>
      )}
    </div>
  );
}

/** Программы, которые можно подключить. Одну программу можно добавить несколько раз. */
function CliPrograms({
  onAdded,
}: {
  onAdded: (added: { id: string; needsLogin: boolean }) => void;
}) {
  const presets = useRetrStore((s) => s.harnessPresets);
  const harnesses = useRetrStore((s) => s.harnesses);
  const scanning = useRetrStore((s) => s.harnessesLoading);
  const loadHarnesses = useRetrStore((s) => s.loadHarnesses);
  const [busy, setBusy] = useState(false);

  const status = (p: (typeof HARNESS_STATIC_PRESETS)[number]): ReactNode => {
    const live = presetForKind(p.kind, presets);
    const version = live.version ? t(", версия {version}", { version: live.version }) : "";
    if (!live.installed)
      return t("Не найдена. Установка: {install_hint}", { install_hint: t(p.install_hint) });
    return t("{rest}Найдена на этом компьютере{version}", {
      rest: p.experimental ? t("Экспериментально. ") : "",
      version,
    });
  };

  return (
    <div className="connection-panel bracket" data-testid="cli-programs">
      {HARNESS_STATIC_PRESETS.map((p) => {
        const added = harnesses.some((h) => inferHarnessKind(h) === p.kind);
        return (
          <div className="simple-row" key={p.kind}>
            <span>
              <strong>{p.default_name}</strong>
              <small>{status(p)}</small>
            </span>
            <button
              type="button"
              className="btn"
              disabled={busy}
              aria-label={t("Добавить {default_name}", { default_name: p.default_name })}
              onClick={async () => {
                setBusy(true);
                const res = await addCliProfile(p.kind);
                setBusy(false);
                if (res) onAdded(res);
              }}
              data-testid={`add-harness-preset-${p.kind}`}
            >
              {added ? t("Ещё аккаунт") : t("Добавить")}
            </button>
          </div>
        );
      })}
      <div className="panel-foot">
        <span className="work-note">
          {t("У каждого подключения свой вход, отдельный от программы.")}
        </span>
        <button
          type="button"
          className="btn is-quiet"
          disabled={scanning}
          onClick={() => void loadHarnesses()}
          data-testid="harnesses-redetect-btn"
        >
          {scanning ? t("Ищу") : t("Найти снова")}
        </button>
      </div>
    </div>
  );
}
