import type { CharacterCard, EntryRow } from "../api/types";

/** Кто говорит: имя из Библии, иначе тег из игры. */
export function speakerLabel(
  entry: Pick<EntryRow, "speaker_tag" | "block_kind">,
  characters: ReadonlyArray<CharacterCard> | undefined,
): string {
  const tag = entry.speaker_tag;
  if (tag) {
    const card = characters?.find((c) => c.tag === tag);
    return card?.translated_name || card?.original_name || tag;
  }
  if (entry.block_kind === "choice") return "Выбор";
  return entry.block_kind === "string" ? "Интерфейс" : "Рассказчик";
}
