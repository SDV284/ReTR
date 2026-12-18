/** Слушатели событий Rust → фронт. */

import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentEvent,
  ExitRequestedPayload,
  HarnessAuthEvent,
  JobFinishedPayload,
  JobProgressPayload,
  UpdateProgressPayload,
} from "./types";

export function onExitRequested(
  cb: (payload: ExitRequestedPayload) => void,
): Promise<UnlistenFn> {
  return listen<ExitRequestedPayload>("app://exit_requested", (event) => cb(event.payload));
}

export function onJobProgress(cb: (payload: JobProgressPayload) => void): Promise<UnlistenFn> {
  return listen<JobProgressPayload>("job://progress", (event) => cb(event.payload));
}

export function onJobFinished(cb: (payload: JobFinishedPayload) => void): Promise<UnlistenFn> {
  return listen<JobFinishedPayload>("job://finished", (event) => cb(event.payload));
}

export function onAgentEvent(cb: (payload: AgentEvent) => void): Promise<UnlistenFn> {
  return listen<AgentEvent>("agent://event", (event) => cb(event.payload));
}

export function onHarnessAuthEvent(
  cb: (payload: HarnessAuthEvent) => void,
): Promise<UnlistenFn> {
  return listen<HarnessAuthEvent>("harness://auth-event", (event) => cb(event.payload));
}

export function onUpdateProgress(
  cb: (payload: UpdateProgressPayload) => void,
): Promise<UnlistenFn> {
  return listen<UpdateProgressPayload>("app://update_progress", (event) => cb(event.payload));
}
