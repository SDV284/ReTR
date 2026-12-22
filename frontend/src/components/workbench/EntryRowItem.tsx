import { memo, useState } from "react";
import type { EntryRow } from "../../api/types";
import { useRetrStore } from "../../store/retr";
import { computeWordDiff, renderRenpyTokens } from "../../utils/tokens";
import {
  IconCheck,
  IconClose,
  IconDoubleCheck,
  IconSparkles,
  IconStar,
} from "../common/Icons";

interface EntryRowItemProps {
  entry: EntryRow;
  showStageStrip: boolean;
  isSelected: boolean;
}

export const EntryRowItem = memo(function EntryRowItem({
  entry,
  showStageStrip,
  isSelected,
}: EntryRowItemProps) {
  const draft = useRetrStore((s) => s.drafts[entry.id]);
  const candIdxRaw = useRetrStore((s) => s.candidateIndex[entry.id] ?? 0);
  const inlineEditEntryId = useRetrStore((s) => s.inlineEditEntryId);
  const inlineEditBusy = useRetrStore((s) => s.inlineEditBusy);

  const selectEntry = useRetrStore((s) => s.selectEntry);
  const attachEntryToActiveSession = useRetrStore((s) => s.attachEntryToActiveSession);
  const setDraft = useRetrStore((s) => s.setDraft);
  const clearDraft = useRetrStore((s) => s.clearDraft);
  const commitDraft = useRetrStore((s) => s.commitDraft);
  const cycleCandidate = useRetrStore((s) => s.cycleCandidate);
  const toggleBookmark = useRetrStore((s) => s.toggleBookmark);
  const setReviewStatus = useRetrStore((s) => s.setReviewStatus);
  const acceptSingle = useRetrStore((s) => s.acceptSingle);
  const rejectScope = useRetrStore((s) => s.rejectScope);
  const setInlineEditEntryId = useRetrStore((s) => s.setInlineEditEntryId);
  const runInlineEdit = useRetrStore((s) => s.runInlineEdit);
  const resolveQaIssue = useRetrStore((s) => s.resolveQaIssue);
  const setRightPanelTab = useRetrStore((s) => s.setRightPanelTab);

  const [editing, setEditing] = useState(false);
  const [inlineInstruction, setInlineInstruction] = useState("");

  const hasDraft = draft !== undefined;
  const isManualDraftModified = hasDraft && draft !== entry.current_text;
  const isEditing = editing || isManualDraftModified;
  const editValue = hasDraft ? draft : entry.current_text;
  const isInlineOpen = inlineEditEntryId === entry.id;

  const stagedList = entry.pending_staged;
  const hasStaged = stagedList.length > 0;
  const candIdx = hasStaged ? candIdxRaw % stagedList.length : 0;
  const activeCand = hasStaged ? stagedList[candIdx] : null;
  const isCandStale = Boolean(activeCand && (activeCand.is_stale || isManualDraftModified));
  const diffChunks = activeCand
    ? computeWordDiff(entry.current_text, activeCand.proposed_text)
    : [];

  const rowClasses = [
    "entry-row",
    isSelected ? "selected" : "",
    hasStaged ? "has-staged" : "",
    isManualDraftModified ? "has-manual-draft" : "",
    entry.qa_status === "error" ? "has-err" : "",
    entry.review_status === "approved" && !hasStaged && !isManualDraftModified && entry.qa_status !== "error"
      ? "is-approved"
      : "",
  ]
    .filter(Boolean)
    .join(" ");

  const dirs = entry.context?.stage_directions ?? [];

  const submitInlineEdit = async () => {
    const instr = inlineInstruction.trim();
    if (!instr) return;
    const ok = await runInlineEdit([entry.id], instr);
    if (ok) setInlineInstruction("");
  };

  return (
    <div>
      {showStageStrip && dirs.length > 0 && (
        <div className="stage-strip">
          {dirs.map((d, i) => (
            <span key={i}>
              {i > 0 && <span style={{ opacity: 0.4, marginRight: 8 }}>·</span>}
              {d}
            </span>
          ))}
        </div>
      )}

      {/* Inline Ctrl+K instruction bar directly above the active row */}
      {isInlineOpen && (
        <div
          className="stage-strip ctrlk-strip"
          data-testid={`inline-ctrlk-${entry.id}`}
          onClick={(e) => e.stopPropagation()}
        >
          <span className="badge staged">✦ Ctrl+K</span>
          <input
            className="m3-input"
            style={{ flex: 1, padding: "3px 7px", fontSize: 11.5 }}
            autoFocus
            placeholder="Инструкция агенту для этой строки (напр. «разговорнее», «короче»)…"
            value={inlineInstruction}
            disabled={inlineEditBusy}
            onChange={(e) => setInlineInstruction(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                void submitInlineEdit();
              } else if (e.key === "Escape") {
                e.preventDefault();
                setInlineEditEntryId(null);
              }
            }}
          />
          <button
            type="button"
            className="m3-btn primary sm"
            disabled={inlineEditBusy || !inlineInstruction.trim()}
            onClick={() => void submitInlineEdit()}
          >
            {inlineEditBusy ? "…" : "Применить"}
          </button>
          <button
            type="button"
            className="icon-btn"
            onClick={() => setInlineEditEntryId(null)}
            aria-label="Закрыть Ctrl+K"
          >
            <IconClose size={11} />
          </button>
        </div>
      )}

      <div
        className={rowClasses}
        onClick={() => void selectEntry(entry.id)}
        data-entry-id={entry.id}
      >
        {/* Column 1: Speaker + index + bookmark */}
        <div className="entry-meta-col">
          <div className="entry-meta-top">
            <span className="entry-num">#{entry.order_index + 1}</span>
            <button
              type="button"
              className="icon-btn"
              style={{
                width: 20,
                height: 20,
                color: entry.bookmarked ? "var(--primary)" : undefined,
              }}
              title={entry.bookmarked ? "Снять закладку" : "Добавить закладку"}
              aria-label="Закладка"
              onClick={(e) => {
                e.stopPropagation();
                void toggleBookmark(entry.id, !entry.bookmarked);
              }}
            >
              <IconStar size={12} filled={entry.bookmarked} />
            </button>
          </div>
          <span className="entry-spk" title={entry.speaker_tag ?? entry.block_kind}>
            {entry.speaker_tag ?? (entry.block_kind === "string" ? "UI" : "—")}
          </span>
        </div>

        {/* Column 2: Original with [var] and {tag} chips */}
        <div className="entry-orig">{renderRenpyTokens(entry.original_text)}</div>

        {/* Column 3: Inline Diff (if candidate) + Editable Translation + Status/QA */}
        <div className="entry-trans-col">
          {activeCand && (
            <div
              className={`diff-box ${isCandStale ? "stale" : ""}`}
              data-testid={`staged-diff-${entry.id}`}
            >
              <div className="diff-line">
                {diffChunks.map((ch, idx) =>
                  ch.kind === "del" ? (
                    <span key={idx} className="diff-del">
                      {ch.text}
                    </span>
                  ) : ch.kind === "add" ? (
                    <span key={idx} className="diff-add">
                      {renderRenpyTokens(ch.text)}
                    </span>
                  ) : (
                    <span key={idx}>{renderRenpyTokens(ch.text)}</span>
                  ),
                )}
              </div>

              {activeCand.qa_issues.length > 0 && (
                <div style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                  {activeCand.qa_issues.map((iss, i) => (
                    <span
                      key={i}
                      className={`badge ${iss.severity === "error" ? "err" : "warn"}`}
                      title={iss.message}
                    >
                      {iss.code}: {iss.message}
                    </span>
                  ))}
                </div>
              )}

              <div className="diff-meta">
                <div style={{ display: "flex", alignItems: "center", gap: 5, flexWrap: "wrap" }}>
                  {isCandStale && (
                    <span
                      className="badge warn"
                      title="Текст изменён вручную после создания этого предложения"
                      data-testid={`staged-stale-${entry.id}`}
                    >
                      {isManualDraftModified
                        ? "Устарело · есть ручной черновик"
                        : `Устарело (rev ${activeCand.base_rev} → ${entry.rev})`}
                    </span>
                  )}
                  <span>{activeCand.reason ?? "Предложение агента"}</span>
                </div>

                <div className="mini-acts" onClick={(e) => e.stopPropagation()}>
                  {stagedList.length > 1 && (
                    <button
                      type="button"
                      className="mini-act"
                      title="Переключить кандидата"
                      onClick={() => cycleCandidate(entry.id, stagedList.length)}
                    >
                      {candIdx + 1}/{stagedList.length}
                    </button>
                  )}
                  <button
                    type="button"
                    className="mini-act ok"
                    disabled={isManualDraftModified}
                    title={
                      isManualDraftModified
                        ? "Сначала сохраните или отмените ручной черновик"
                        : "Принять предложение в черновик (Draft)"
                    }
                    onClick={() => void acceptSingle(activeCand.id, null, false)}
                  >
                    <IconCheck size={11} /> В черновик
                  </button>
                  <button
                    type="button"
                    className="mini-act ok"
                    disabled={isManualDraftModified}
                    title={
                      isManualDraftModified
                        ? "Сначала сохраните или отмените ручной черновик"
                        : "Принять и утвердить (Approved)"
                    }
                    onClick={() => void acceptSingle(activeCand.id, null, true)}
                  >
                    <IconDoubleCheck size={11} />
                  </button>
                  <button
                    type="button"
                    className="mini-act no"
                    title="Отклонить предложение"
                    onClick={() =>
                      void rejectScope({ kind: "staged_id", staged_id: activeCand.id })
                    }
                  >
                    <IconClose size={10} />
                  </button>
                </div>
              </div>
            </div>
          )}

          {isEditing ? (
            <textarea
              className={`entry-edit-input ${isManualDraftModified ? "dirty-draft" : ""}`}
              rows={Math.min(6, Math.max(2, Math.ceil(editValue.length / 48)))}
              value={editValue}
              autoFocus={editing}
              aria-label={`Перевод реплики #${entry.order_index + 1}`}
              placeholder="Введите перевод… (Ctrl+Enter сохранить, Esc отменить)"
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => setDraft(entry.id, e.target.value)}
              onBlur={() => {
                setEditing(false);
                if (hasDraft) void commitDraft(entry.id);
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                  e.preventDefault();
                  setEditing(false);
                  void commitDraft(entry.id);
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  setEditing(false);
                  clearDraft(entry.id);
                }
              }}
            />
          ) : (
            <div
              className={`entry-read-box ${!entry.current_text ? "placeholder" : ""}`}
              onClick={(e) => {
                e.stopPropagation();
                void selectEntry(entry.id);
                setDraft(entry.id, entry.current_text);
                setEditing(true);
              }}
              title="Кликните для редактирования"
            >
              {entry.current_text ? renderRenpyTokens(entry.current_text) : "Нет перевода…"}
            </div>
          )}

          {/* Footer: Current status vs Manual draft vs Candidate, QA badges, Chat / Ctrl+K / Approve */}
          <div className="entry-foot">
            <div className="entry-foot-left">
              {isManualDraftModified && (
                <span className="badge warn" data-testid={`entry-manual-draft-${entry.id}`}>
                  Ручной черновик
                </span>
              )}
              {entry.review_status === "approved" && !isManualDraftModified && (
                <span className="badge ok">✓ Вычитано</span>
              )}
              {entry.review_status === "draft" && !isManualDraftModified && (
                <span className="badge">Черновик</span>
              )}
              {entry.review_status === "untranslated" && !isManualDraftModified && (
                <span className="badge">Нет перевода</span>
              )}
              {entry.missing_on_disk && (
                <span
                  className="badge warn"
                  title="Этой строки больше нет в файле игры. Перевод сохранён в базе и вернётся, если строка появится снова."
                >
                  нет на диске
                </span>
              )}
              {hasStaged && <span className="badge staged">Предложение</span>}
              {entry.qa_issues.map((iss, idx) => (
                <span
                  key={idx}
                  className={`badge ${iss.severity === "error" ? "err" : "warn"}`}
                  title={iss.message}
                >
                  {iss.code}
                  <button
                    type="button"
                    className="ctx-chip-x"
                    title="Игнорировать это QA-замечание для текущей ревизии"
                    onClick={(e) => {
                      e.stopPropagation();
                      void resolveQaIssue(entry.id, iss.code, "ignore", "Проверено вручную");
                    }}
                  >
                    ✓
                  </button>
                </span>
              ))}
            </div>

            <div className="entry-foot-right" onClick={(e) => e.stopPropagation()}>
              {isManualDraftModified && (
                <>
                  <button
                    type="button"
                    className="m3-btn ghost sm"
                    style={{ padding: "1px 6px", fontSize: 10.5 }}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      setEditing(false);
                      clearDraft(entry.id);
                    }}
                  >
                    Отменить
                  </button>
                  <button
                    type="button"
                    className="m3-btn primary sm"
                    style={{ padding: "1px 6px", fontSize: 10.5 }}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => {
                      setEditing(false);
                      void commitDraft(entry.id);
                    }}
                  >
                    Сохранить
                  </button>
                </>
              )}
              <button
                type="button"
                className="m3-btn ghost sm"
                style={{ padding: "1px 6px", fontSize: 10.5 }}
                title="Обсудить реплику в чате справа"
                onClick={() => {
                  void selectEntry(entry.id);
                  attachEntryToActiveSession(entry);
                  setRightPanelTab("chat");
                }}
              >
                <IconSparkles size={11} /> В чат
              </button>
              <button
                type="button"
                className="m3-btn ghost sm"
                style={{ padding: "1px 6px", fontSize: 10.5 }}
                title="Быстрая правка агентом (Ctrl+K)"
                onClick={() => {
                  void selectEntry(entry.id);
                  setInlineEditEntryId(isInlineOpen ? null : entry.id);
                }}
              >
                Ctrl+K
              </button>
              {entry.current_text.trim() !== "" && (
                <button
                  type="button"
                  className="m3-btn ghost sm"
                  style={{ padding: "1px 6px", fontSize: 10.5 }}
                  onClick={() =>
                    void setReviewStatus(
                      entry.id,
                      entry.review_status === "approved" ? "draft" : "approved",
                    )
                  }
                >
                  {entry.review_status === "approved" ? "Снять отметку" : "Утвердить"}
                </button>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
});
