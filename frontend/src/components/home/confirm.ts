import { t } from "../../i18n";
import { useUiStore } from "../../store/ui";

export async function confirmDeleteApiKey(name: string) {
  const result = await useUiStore.getState().confirm({
    title: t("Удалить ключ «{name}»?", { name }),
    message: t("Ключ будет удалён из системного хранилища. Само подключение останется."),
    buttons: [
      { id: "cancel", label: t("Отмена") },
      { id: "delete", label: t("Удалить ключ"), variant: "danger" },
    ],
  });
  return result === "delete";
}

export async function confirmRemoval(name: string, source: "api" | "cli") {
  const result = await useUiStore.getState().confirm({
    title: t("Удалить «{name}»?", { name }),
    message:
      source === "cli"
        ? t("ReTR удалит свой профиль и данные входа. Сама программа останется на компьютере.")
        : t("Сохранённый ключ тоже будет удалён."),
    buttons: [
      { id: "cancel", label: t("Отмена") },
      { id: "delete", label: t("Удалить"), variant: "danger" },
    ],
  });
  return result === "delete";
}
