import { useUiStore } from "../../store/ui";

export async function confirmDeleteApiKey(name: string) {
  const result = await useUiStore.getState().confirm({
    title: `Удалить ключ «${name}»?`,
    message: "Ключ будет удалён из системного хранилища. Само подключение останется.",
    buttons: [
      { id: "cancel", label: "Отмена" },
      { id: "delete", label: "Удалить ключ", variant: "danger" },
    ],
  });
  return result === "delete";
}

export async function confirmRemoval(name: string, source: "api" | "cli") {
  const result = await useUiStore.getState().confirm({
    title: `Удалить «${name}»?`,
    message:
      source === "cli"
        ? "ReTR удалит свой профиль и данные входа. Сама программа останется на компьютере."
        : "Сохранённый ключ тоже будет удалён.",
    buttons: [
      { id: "cancel", label: "Отмена" },
      { id: "delete", label: "Удалить", variant: "danger" },
    ],
  });
  return result === "delete";
}
