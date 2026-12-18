import { type RefObject, useEffect, useRef } from "react";

let bodyInertLocks = 0;
let bodyWasInertBeforeLock = false;

function acquireBodyInert(root: HTMLElement): () => void {
  const body = document.querySelector<HTMLElement>(".retr-body");
  // Вешаем inert только на рабочую область `.retr-body` (не на TitleBar и не на Toasts),
  // и только если сам диалог смонтирован вне `.retr-body`.
  if (!body || body.contains(root)) return () => {};
  if (bodyInertLocks === 0) {
    bodyWasInertBeforeLock = Boolean(body.inert);
    if (!bodyWasInertBeforeLock) {
      body.inert = true;
      body.setAttribute("aria-hidden", "true");
    }
  }
  bodyInertLocks += 1;
  return () => {
    bodyInertLocks = Math.max(0, bodyInertLocks - 1);
    if (bodyInertLocks === 0 && !bodyWasInertBeforeLock) {
      body.inert = false;
      body.removeAttribute("aria-hidden");
    }
  };
}

// Only the topmost dialog owns Tab and Escape. Restore focus when it unmounts.
// `active` must be true only while the dialog is mounted/visible so dialogs that
// stay mounted but render `null` re-arm their listeners when they open.
export function useDialogKeys(
  ref: RefObject<HTMLElement>,
  close?: () => void,
  enabled = true,
  active = true,
) {
  const closeRef = useRef(close);
  closeRef.current = close;
  useEffect(() => {
    const root = ref.current;
    if (!root || !enabled || !active) return;
    const previous = document.activeElement;
    const releaseInert = acquireBodyInert(root);

    const targets = () =>
      Array.from(
        root.querySelectorAll<HTMLElement>(
          'button:not(:disabled),input:not(:disabled),textarea:not(:disabled),select:not(:disabled),a[href],[tabindex="0"]',
        ),
      ).filter(
        (el) =>
          !el.closest("[hidden]") &&
          !el.closest("[inert]") &&
          getComputedStyle(el).display !== "none",
      );

    const listOnOpen = targets();
    const firstFocus = listOnOpen.find((el) => el.hasAttribute("aria-current")) ?? listOnOpen[0];
    if (firstFocus) {
      firstFocus.focus();
    } else {
      if (!root.hasAttribute("tabindex")) root.setAttribute("tabindex", "-1");
      root.focus();
    }

    function key(e: KeyboardEvent) {
      const dialogs = document.querySelectorAll('[aria-modal="true"]');
      if (dialogs[dialogs.length - 1] !== root) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closeRef.current?.();
        return;
      }
      if (e.key !== "Tab") return;
      const list = targets();
      if (!list.length) {
        e.preventDefault();
        root.focus();
        return;
      }
      const first = list[0],
        last = list[list.length - 1];
      if (
        !root.contains(document.activeElement) ||
        document.activeElement === (e.shiftKey ? first : last)
      ) {
        e.preventDefault();
        e.stopPropagation();
        (e.shiftKey ? last : first).focus();
      }
    }

    // Capture phase ensures background editors never see Escape/Tab first.
    window.addEventListener("keydown", key, true);
    return () => {
      window.removeEventListener("keydown", key, true);
      releaseInert();
      if (previous instanceof HTMLElement && previous.isConnected) previous.focus();
    };
  }, [ref, enabled, active]);
}
