import { useMemo } from "react";
import DOMPurify from "dompurify";
import { marked } from "marked";
import { openUrl } from "@tauri-apps/plugin-opener";

marked.setOptions({
  gfm: true,
  breaks: true,
});

const ALLOWED_TAGS = [
  "p",
  "br",
  "hr",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "strong",
  "b",
  "em",
  "i",
  "u",
  "s",
  "del",
  "mark",
  "code",
  "pre",
  "blockquote",
  "ul",
  "ol",
  "li",
  "table",
  "thead",
  "tbody",
  "tr",
  "th",
  "td",
  "details",
  "summary",
  "a",
  "span",
  "div",
  "sub",
  "sup",
  "kbd",
];

const ALLOWED_ATTR = ["href", "title", "target", "rel", "open", "align", "colspan", "rowspan"];

interface MarkdownMessageProps {
  content: string;
  compact?: boolean;
}

/**
 * Рендерит Markdown (GFM: таблицы, списки, цитаты, код) и безопасный HTML
 * (`<details>`, `<summary>`, `<mark>`, `<b>`, `<table>` и т.д.) через DOMPurify.
 */
export function MarkdownMessage({ content, compact = false }: MarkdownMessageProps) {
  const safeHtml = useMemo(() => {
    if (!content) return "";
    const rawHtml = marked.parse(content, { async: false });
    return DOMPurify.sanitize(typeof rawHtml === "string" ? rawHtml : "", {
      ALLOWED_TAGS,
      ALLOWED_ATTR,
      FORBID_TAGS: ["script", "style", "iframe", "object", "embed", "form", "input"],
      FORBID_ATTR: ["onerror", "onload", "onclick", "onmouseover", "style"],
    });
  }, [content]);

  if (!safeHtml) return null;

  return (
    <div
      className={`md-content ${compact ? "compact" : ""}`}
      // Ссылки открываем в браузере: иначе страница заменила бы собой программу.
      onClick={(e) => {
        const link = (e.target as HTMLElement).closest?.("a");
        if (!link) return;
        e.preventDefault();
        if (/^https?:/i.test(link.href)) void openUrl(link.href).catch(() => {});
      }}
      // HTML санитайзится через DOMPurify с жёстким allowlist тегов и атрибутов.
      dangerouslySetInnerHTML={{ __html: safeHtml }}
    />
  );
}
