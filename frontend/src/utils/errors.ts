import { t } from "../i18n";

/** Human-friendly localization for transport/probe errors while keeping raw detail in `title`. */
export function localizeProbeError(raw: string): string {
  const lower = raw.toLowerCase();
  if (
    lower.includes("builder error") ||
    lower.includes("relative url") ||
    lower.includes("invalid url") ||
    lower.includes("invalid request url") ||
    lower.includes("invalid parameter")
  ) {
    return t(
      "Некорректный адрес или параметры запроса. Проверьте URL (например, http://127.0.0.1:11434/v1).",
    );
  }
  if (lower.includes("timed out") || lower.includes("timeout")) {
    return t("Сервер не ответил вовремя. Проверьте, что он запущен и доступен.");
  }
  if (
    lower.includes("failed to connect") ||
    lower.includes("error sending request") ||
    lower.includes("connection refused") ||
    lower.includes("connect error") ||
    lower.includes("dns error")
  ) {
    return t("Не удалось подключиться к серверу. Проверьте адрес и доступность сети.");
  }
  if (
    lower.includes("http 401") ||
    lower.includes("http 403") ||
    lower.includes("authentication") ||
    lower.includes("api key")
  ) {
    return t("Сервер отклонил ключ доступа. Проверьте API-ключ.");
  }
  if (lower.includes("http 404") || lower.includes("model not found")) {
    return t("Эндпоинт или модель не найдены. Проверьте URL и название модели.");
  }
  if (lower.includes("http 429") || lower.includes("rate limit")) {
    return t("Превышен лимит запросов. Попробуйте позже.");
  }
  return raw;
}
