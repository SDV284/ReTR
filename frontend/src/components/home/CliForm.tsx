import { type FormEvent, useState } from "react";
import { t } from "../../i18n";
import { tb } from "../../i18n/backend";
import type { HarnessDetectedInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { inferHarnessKind, presetForKind } from "../../utils/harnessPresets";
import { SwitchRow } from "../common/parts";

/** Параметры профиля программы: название, путь, модель, аргументы и изоляция. */
export function CliForm({
  harness: h,
  onClose,
}: {
  harness: HarnessDetectedInfo;
  onClose: () => void;
}) {
  const upsertHarness = useRetrStore((s) => s.upsertHarness);
  const [name, setName] = useState(h.name);
  const [binary, setBinary] = useState(h.binary_override ?? "");
  const [model, setModel] = useState(h.default_model ?? "");
  const [args, setArgs] = useState((h.extra_args ?? []).join(" "));
  const [strict, setStrict] = useState(h.strict_isolation);
  const kind = inferHarnessKind(h);

  const save = async (e: FormEvent) => {
    e.preventDefault();
    const ok = await upsertHarness({
      id: h.id,
      name: name.trim() || h.name,
      kind,
      driver_kind: h.driver_kind,
      binary_override: binary.trim() || null,
      default_model: model.trim(),
      reasoning: h.reasoning,
      extra_args: args.trim().split(/\s+/).filter(Boolean),
      strict_isolation: strict,
    });
    if (ok) onClose();
  };

  return (
    <form
      className="connection-panel bracket"
      onSubmit={(e) => void save(e)}
      aria-label={t("Изменить {name}", { name: h.name })}
      data-testid={`harness-form-${h.id}`}
    >
      <div className="field-pair">
        <label className="field">
          {t("Название")}
          <input
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            data-testid={`harness-name-input-${h.id}`}
          />
        </label>
        <label className="field">
          {t("Модель")}
          <input
            value={model}
            onChange={(e) => setModel(e.target.value)}
            placeholder={t("Как в самой программе")}
            spellCheck={false}
          />
        </label>
      </div>
      <label className="field">
        {t("Путь к программе")}
        <input
          value={binary}
          onChange={(e) => setBinary(e.target.value)}
          placeholder={h.binary_path ?? presetForKind(kind).default_binary}
          spellCheck={false}
        />
      </label>
      <label className="field">
        {t("Дополнительные аргументы через пробел")}
        <input value={args} onChange={(e) => setArgs(e.target.value)} spellCheck={false} />
      </label>
      <SwitchRow
        title={t("Строгая изоляция")}
        hint={t(
          "Программа работает только через инструменты ReTR, без доступа к файлам и командной строке",
        )}
        checked={strict}
        onChange={setStrict}
        testId={`harness-strict-${h.id}`}
      />
      <div className="panel-foot">
        <span className="work-note">
          {h.version_warning
            ? tb(h.version_warning)
            : h.version
              ? t("Версия {version}", { version: h.version })
              : ""}
        </span>
        <span className="btn-row">
          <button type="button" className="btn is-quiet" onClick={onClose}>
            {t("Отмена")}
          </button>
          <button type="submit" className="btn is-primary">
            {t("Сохранить")}
          </button>
        </span>
      </div>
    </form>
  );
}
