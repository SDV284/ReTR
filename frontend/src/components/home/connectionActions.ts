import type { HarnessDetectedInfo, HarnessKind } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { makeNewHarnessProfile, worksWithoutLogin } from "../../utils/harnessPresets";

export function needsLogin(h: HarnessDetectedInfo): boolean {
  return h.installed && h.auth_status === "unauthenticated" && !worksWithoutLogin(h);
}

/**
 * Добавляет изолированный профиль программы. Если других подключений нет,
 * а вход не нужен, сразу выбирает его.
 */
export async function addCliProfile(
  kind: HarnessKind,
): Promise<{ id: string; needsLogin: boolean } | null> {
  const store = useRetrStore.getState();
  const hadSource = Boolean(store.activeHarnessId) || store.endpoints.length > 0;
  const profile = makeNewHarnessProfile(kind, store.harnesses);
  if (!(await store.upsertHarness(profile, { silent: true }))) return null;
  const added = useRetrStore.getState().harnesses.find((h) => h.id === profile.id);
  const login = Boolean(added && needsLogin(added));
  if (added?.installed && !login && !hadSource) await store.setActiveHarness(added.id);
  return { id: profile.id, needsLogin: login };
}
