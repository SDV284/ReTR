import { type ConfirmButton, useUiStore } from "../../store/ui";
import { Modal } from "./Modal";

/** Отмена стоит слева, главное действие справа. */
const ORDER = { default: 0, danger: 1, primary: 2 } as const;
const byWeight = (a: ConfirmButton, b: ConfirmButton) =>
  ORDER[a.variant ?? "default"] - ORDER[b.variant ?? "default"];

/** Маленькое окно с вопросом (`useUiStore.confirm`). */
export function ConfirmDialog() {
  const state = useUiStore((s) => s.confirmState);
  const resolve = useUiStore((s) => s.resolveConfirm);
  if (!state) return null;
  return (
    <Modal
      title={state.title}
      onClose={() => resolve(null)}
      footer={[...state.buttons].sort(byWeight).map((b) => (
        <button
          key={b.id}
          type="button"
          className={`btn ${
            b.variant === "primary" ? "is-primary" : b.variant === "danger" ? "is-danger" : "is-quiet"
          }`}
          onClick={() => resolve(b.id)}
        >
          {b.label}
        </button>
      ))}
    >
      <p>{state.message}</p>
      {state.details && state.details.length > 0 && (
        <dl>
          {state.details.map(([name, value]) => (
            <div key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </Modal>
  );
}
