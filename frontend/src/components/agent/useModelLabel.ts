import { useCallback } from "react";
import type { HarnessModelInfo } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { reasoningLabel } from "./ModelPickerPopover";

/** `gemini-4-neon-high` → «Gemini Neon · Высокий». Незнакомый ID возвращается как есть. */
export function modelLabel(
  id: string,
  harnessModels: Record<string, HarnessModelInfo[]>,
  harnessId?: string | null,
): string {
  const own = harnessId ? (harnessModels[harnessId] ?? []) : [];
  // Список другого профиля той же программы подходит, пока свой не загружен.
  for (const m of [...own, ...Object.values(harnessModels).flat()]) {
    if (m.id === id) return m.display_name || id;
    const level = m.reasoning_levels?.find((r) => r.model_id_override === id);
    if (level) return `${m.display_name || m.id} · ${reasoningLabel(level.value)}`;
  }
  return id;
}

export function useModelLabel(): (id: string, harnessId?: string | null) => string {
  const harnessModels = useRetrStore((s) => s.harnessModels);
  return useCallback(
    (id, harnessId) => modelLabel(id, harnessModels ?? {}, harnessId),
    [harnessModels],
  );
}
