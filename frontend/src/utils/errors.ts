/** Human-friendly localization for transport/probe errors while keeping raw detail in `title`. */
export function localizeProbeError(raw: string, lang: "ru" | "en"): string {
  const lower = raw.toLowerCase();
  const ru = lang === "ru";
  if (
    lower.includes("builder error") ||
    lower.includes("relative url") ||
    lower.includes("invalid url") ||
    lower.includes("invalid request url") ||
    lower.includes("invalid parameter")
  ) {
    return ru
      ? "Некорректный адрес или параметры запроса. Проверьте URL (например, http://127.0.0.1:11434/v1)."
      : "Invalid request URL or parameters. Check the URL (for example, http://127.0.0.1:11434/v1).";
  }
  if (lower.includes("timed out") || lower.includes("timeout")) {
    return ru
      ? "Сервер не ответил вовремя. Проверьте, что он запущен и доступен."
      : "The server did not respond in time. Make sure it is running and reachable.";
  }
  if (
    lower.includes("failed to connect") ||
    lower.includes("error sending request") ||
    lower.includes("connection refused") ||
    lower.includes("connect error") ||
    lower.includes("dns error")
  ) {
    return ru
      ? "Не удалось подключиться к серверу. Проверьте адрес и доступность сети."
      : "Could not connect to the server. Check the address and network availability.";
  }
  if (
    lower.includes("http 401") ||
    lower.includes("http 403") ||
    lower.includes("authentication") ||
    lower.includes("api key")
  ) {
    return ru
      ? "Сервер отклонил ключ доступа. Проверьте API-ключ."
      : "The server rejected the API key. Check your credentials.";
  }
  if (lower.includes("http 404") || lower.includes("model not found")) {
    return ru
      ? "Эндпоинт или модель не найдены. Проверьте URL и название модели."
      : "Endpoint or model not found. Check the URL and model name.";
  }
  if (lower.includes("http 429") || lower.includes("rate limit")) {
    return ru
      ? "Превышен лимит запросов. Попробуйте позже."
      : "Rate limit exceeded. Try again later.";
  }
  return raw;
}
