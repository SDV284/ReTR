import { useUiStore } from "../../store/ui";

const paths = {
  link: "M10 13a5 5 0 0 0 7 .2l4-4a5 5 0 0 0-7-7L12 4M14 11a5 5 0 0 0-7-.2l-4 4a5 5 0 0 0 7 7l2-1.8",
  terminal: "M3 4h18v16H3zM7 9l3 3-3 3m6 0h4",
  local: "M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3m7 4h-3m3 6h-3m-4 7v-3m-6 3v-3m-7-4h3m-3-6h3",
  edit: "M4 16 17 3l4 4-13 13-5 1zM14 6l4 4",
  key: "M15 3a6 6 0 0 0-5.5 8.5L2 19v3h4v-3h4l3-3.5A6.5 6.5 0 1 0 15 3M17 7l.1.1",
  display: "M3 4h18v13H3zM8 21h8m-4-4v4",
  folder: "M2 18V6a2 2 0 0 1 2-2h5l3 3h8q2 0 2 2v2M2 19l2.7-8H23l-2.6 8q-.3 1-1.6 1H3q-1 0-1-1Z",
  info: "M12 2a10 10 0 1 1 0 20 10 10 0 1 1 0-20M12 11v5m0-9v.5",
  arrow: "M5 19 19 5M6 5h13v13",
  plus: "M12 5v14M5 12h14",
};
export function SettingIcon({ name, size = 17 }: { name: keyof typeof paths; size?: number }) {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      height={size}
      width={size}
      fill="none"
      stroke="currentColor"
      strokeWidth={1.7}
      strokeLinecap="square"
    >
      <path d={paths[name]} />
    </svg>
  );
}

export async function confirmDeleteApiKey(name: string) {
  const result = await useUiStore.getState().confirm({
    title: `Удалить API-ключ «${name}»?`,
    message: "Сохранённый ключ будет удалён из системного хранилища. Само подключение останется.",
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
        ? "ReTR удалит подключение и его локальный профиль с данными авторизации. Для повторного подключения потребуется войти заново."
        : "ReTR удалит это подключение и его сохранённый API-ключ из системного хранилища.",
    buttons: [
      { id: "cancel", label: "Отмена" },
      { id: "delete", label: "Удалить", variant: "danger" },
    ],
  });
  return result === "delete";
}
