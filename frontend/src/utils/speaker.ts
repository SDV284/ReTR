import { t } from "../i18n";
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
  if (entry.block_kind === "choice") return t("Выбор");
  return entry.block_kind === "string" ? t("Интерфейс") : t("Рассказчик");
}

/** Имя в оригинале, если в списке показан перевод имени. */
export function speakerOriginal(
  tag: string | null,
  characters: ReadonlyArray<CharacterCard> | undefined,
): string {
  const card = tag ? characters?.find((c) => c.tag === tag) : undefined;
  const { original_name = "", translated_name = "" } = card ?? {};
  return translated_name && original_name !== translated_name ? (original_name ?? "") : "";
}
