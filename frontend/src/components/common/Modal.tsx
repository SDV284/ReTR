import { useRef, type ReactNode } from "react";
import { useDialogKeys } from "./useDialogKeys";

export interface ModalProps {
  title: string;
  onClose?: () => void;
  children: ReactNode;
  footer?: ReactNode;
}

export function Modal({ title, onClose, children, footer }: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);
  useDialogKeys(ref, onClose);

  return (
    <div
      className="dialog-scrim"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose?.();
      }}
    >
      <div className="dialog bracket" ref={ref} role="dialog" aria-modal="true" aria-label={title}>
        <h2>{title}</h2>
        {children}
        {footer && <div className="btn-row is-end">{footer}</div>}
      </div>
    </div>
  );
}
