import type { EntryRow } from "../../api/types";
import { useRetrStore } from "../../store/retr";

export type EntryState = "missing" | "staged" | "empty" | "draft" | "approved";

export function entryState(e: EntryRow): EntryState {
  if (e.missing_on_disk) return "missing";
  if (e.pending_staged.length > 0) return "staged";
  if (e.review_status === "approved") return "approved";
  return e.review_status === "untranslated" ? "empty" : "draft";
}

/** Выбранный вариант предложения. */
export function currentCandidate(e: EntryRow, index: number) {
  const n = e.pending_staged.length;
  return n > 0 ? e.pending_staged[index % n] : null;
}

/** Текст, который человек набрал, но ещё не сохранил. */
export function unsavedText(e: EntryRow): string | null {
  const draft = useRetrStore.getState().drafts[e.id];
  return draft !== undefined && draft !== e.current_text ? draft : null;
}

/** После решения выбираем следующую реплику, которой нужно внимание. */
async function thenNext(id: number, action: () => Promise<boolean>): Promise<boolean> {
  if (!(await action())) return false;
  const { entries, selectedEntryId, selectEntry } = useRetrStore.getState();
  // Пока шла запись, выбрали другую реплику, или решённая ушла из списка: не вмешиваемся.
  if (selectedEntryId !== id) return true;
  const at = entries.findIndex((e) => e.id === id);
  if (at < 0) return true;
  const next = entries.slice(at + 1).find((e) => !["approved", "missing"].includes(entryState(e)));
  if (next) await selectEntry(next.id);
  return true;
}

export function approveEntry(e: EntryRow): Promise<boolean> {
  const st = useRetrStore.getState();
  const typed = unsavedText(e);
  const cand = currentCandidate(e, st.candidateIndex[e.id] ?? 0);
  if (typed !== null) {
    if (!typed.trim()) return Promise.resolve(false);
    return thenNext(e.id, () => st.commitDraft(e.id, "approved"));
  }
  if (cand) return thenNext(e.id, () => st.acceptSingle(cand.id, null, true));
  if (!e.current_text.trim()) return Promise.resolve(false);
  return thenNext(e.id, () => st.setReviewStatus(e.id, "approved"));
}

export function keepAsDraft(e: EntryRow): Promise<boolean> {
  const st = useRetrStore.getState();
  if (unsavedText(e) !== null) return thenNext(e.id, () => st.commitDraft(e.id));
  const cand = currentCandidate(e, st.candidateIndex[e.id] ?? 0);
  if (cand) return thenNext(e.id, () => st.acceptSingle(cand.id, null, false));
  // Сохранять нечего: просто идём дальше.
  return e.current_text.trim() ? thenNext(e.id, () => Promise.resolve(true)) : Promise.resolve(false);
}
