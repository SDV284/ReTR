import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import { api, IpcError } from "./ipc";

describe("api ipc wrappers", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("retrOpenProject sends snake_case args", async () => {
    invokeMock.mockResolvedValue({ name: "Demo" });
    await api.retrOpenProject("/games/demo", "russian");
    expect(invokeMock).toHaveBeenCalledWith("retr_open_project", {
      game_root: "/games/demo",
      target_lang: "russian",
    });
  });

  it("retrUpdateEntry maps entryId/newText/reviewStatus", async () => {
    invokeMock.mockResolvedValue({ entry: {}, overview: {} });
    await api.retrUpdateEntry(42, "Привет", "draft");
    expect(invokeMock).toHaveBeenCalledWith("retr_update_entry", {
      entry_id: 42,
      new_text: "Привет",
      review_status: "draft",
    });
  });

  it("retrAcceptScope forwards scope and clean_only", async () => {
    invokeMock.mockResolvedValue({ report: {} });
    await api.retrAcceptScope({ kind: "file", file_id: 7 }, true);
    expect(invokeMock).toHaveBeenCalledWith("retr_accept_scope", {
      scope: { kind: "file", file_id: 7 },
      clean_only: true,
      mark_approved: false,
    });
  });

  it("retrEndpointKeySet and retrEndpointKeyDelete map id/key", async () => {
    invokeMock.mockResolvedValue({});
    await api.retrEndpointKeySet("ep-1", "secret");
    expect(invokeMock).toHaveBeenCalledWith("retr_endpoint_key_set", {
      id: "ep-1",
      key: "secret",
    });
    await api.retrEndpointKeyDelete("ep-1");
    expect(invokeMock).toHaveBeenCalledWith("retr_endpoint_key_delete", {
      id: "ep-1",
    });
  });

  it("retrExportTl forwards force_overwrite_external", async () => {
    invokeMock.mockResolvedValue({ report: { files_exported: 1, entries_written: 3 } });
    await api.retrExportTl(true);
    expect(invokeMock).toHaveBeenCalledWith("retr_export_tl", {
      force_overwrite_external: true,
    });
  });

  it("retrSaveBibleBatch forwards batch payload", async () => {
    invokeMock.mockResolvedValue({ checkpoint_id: 1, bible: {}, overview: {}, checkpoints: [] });
    const batch = {
      characters: [
        {
          previous_tag: "mira",
          card: {
            tag: "mira_new",
            original_name: "Mira",
            translated_name: "Мира",
            gender: null,
            speech_style: null,
            addressing: {},
            notes: null,
          },
        },
      ],
      glossary: [],
      style_rules_md: null,
    };
    await api.retrSaveBibleBatch(batch);
    expect(invokeMock).toHaveBeenCalledWith("retr_save_bible_batch", { batch });
  });

  it("appExit takes no args", async () => {
    invokeMock.mockResolvedValue({});
    await api.appExit();
    expect(invokeMock).toHaveBeenCalledWith("app_exit", undefined);
  });

  it("wraps backend {code,message} into IpcError", async () => {
    invokeMock.mockRejectedValue({ code: "E_NOT_FOUND", message: "no project" });
    await expect(api.retrProjectState()).rejects.toMatchObject({
      code: "E_NOT_FOUND",
      message: "no project",
    });
    await expect(api.retrProjectState()).rejects.toBeInstanceOf(IpcError);
  });

  it("wraps unknown rejection as E_INTERNAL", async () => {
    invokeMock.mockRejectedValue(new Error("boom"));
    await expect(api.retrProjectState()).rejects.toMatchObject({
      code: "E_INTERNAL",
      message: "boom",
    });
  });
});
