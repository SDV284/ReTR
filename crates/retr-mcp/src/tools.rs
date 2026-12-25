//! JSON Schema определения 16 предметных MCP-инструментов ReTR.

use rpy_ai::ToolDefinition;
use serde_json::json;

/// Полный набор из 15 инструментов ReTR MCP Server.
pub fn tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "project_overview".into(),
            description: "Статистика проекта перевода: языки, число файлов, прогресс по статусам, staged_edits, QA-ошибки/предупреждения, размер Библии.".into(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ToolDefinition {
            name: "list_scenes".into(),
            description: "Список файлов и сцен (label) со счётчиками строк, непереведённых, staged и QA-проблем.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_id": { "type": "integer", "description": "ID файла (опционально)" },
                    "only_untranslated": { "type": "boolean" },
                    "only_qa_issues": { "type": "boolean" },
                    "offset": { "type": "integer", "description": "Откуда продолжить: `next_offset` из прошлого ответа" }
                }
            }),
        },
        ToolDefinition {
            name: "read_scene".into(),
            description: "Читает реплики файла/сцены вместе с AST-ремарками Ren'Py (scene/show/play), карточками участвующих персонажей и релевантными терминами глоссария. Пустые поля не передаются: нет `current`, значит перевода ещё нет. Карточки и термины приходят один раз за ход. Если в ответе есть `next_offset`, продолжай чтение с него.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_id": { "type": "integer" },
                    "scene_label": { "type": "string", "description": "Имя label сцены (опционально)" },
                    "offset": { "type": "integer", "default": 0, "description": "Откуда продолжить: `next_offset` из прошлого ответа" },
                    "limit": { "type": "integer", "default": 50 }
                },
                "required": ["file_id"]
            }),
        },
        ToolDefinition {
            name: "search_entries".into(),
            description: "Поиск по всему проекту (FTS5 или regex) для проверки консистентности терминов и манеры речи персонажей.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "field": { "type": "string", "enum": ["original", "current", "staged"], "default": "original" },
                    "speaker": { "type": "string" },
                    "regex": { "type": "boolean", "default": false },
                    "limit": { "type": "integer", "default": 40 }
                },
                "required": ["query"]
            }),
        },
        ToolDefinition {
            name: "get_bible".into(),
            description: "Чтение Библии перевода: правил стиля, карточек персонажей, глоссария и проектных правил подавления QA.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "section": { "type": "string", "enum": ["rules", "characters", "glossary", "qa_rules", "all"], "default": "all" },
                    "offset": { "type": "integer", "description": "Откуда продолжить: `next_offset` из прошлого ответа" }
                }
            }),
        },
        ToolDefinition {
            name: "update_bible_rules".into(),
            description: "Обновляет Markdown-правила стиля Библии перевода (создаёт откатываемый чекпоинт).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "rules_md": { "type": "string" }
                },
                "required": ["rules_md"]
            }),
        },
        ToolDefinition {
            name: "upsert_character".into(),
            description: "Создаёт или обновляет карточку персонажа в Библии (тег, имя, перевод, пол, стиль речи, обращения). Создаёт чекпоинт.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "tag": { "type": "string" },
                    "original_name": { "type": "string" },
                    "translated_name": { "type": "string" },
                    "gender": { "type": "string", "description": "f, m или nb" },
                    "speech_style": { "type": "string" },
                    "addressing": { "type": "object", "description": "Тег собеседника (для игрока [player]) и форма: на «ты», на «вы» или как называет", "additionalProperties": { "type": "string" } },
                    "notes": { "type": "string" }
                },
                "required": ["tag", "original_name", "translated_name"]
            }),
        },
        ToolDefinition {
            name: "upsert_glossary_term".into(),
            description: "Добавляет или обновляет термин глоссария и пересчитывает QA по проекту. Создаёт чекпоинт.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "source_term": { "type": "string" },
                    "target_term": { "type": "string" },
                    "case_sensitive": { "type": "boolean", "default": false },
                    "forbidden": { "type": "array", "items": { "type": "string" } },
                    "notes": { "type": "string" }
                },
                "required": ["source_term", "target_term"]
            }),
        },
        ToolDefinition {
            name: "stage_edits".into(),
            description: "Записывает предложенные переводы в буфер staged_edits с немедленной проверкой retr-qa и детектом stale-конфликтов. Никогда не правит файлы на диске напрямую. В ответе `problems` перечислены только строки с замечаниями.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "edits": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "entry_id": { "type": "integer" },
                                "proposed_text": { "type": "string" },
                                "expected_rev": { "type": "integer" },
                                "reason": { "type": "string" }
                            },
                            "required": ["entry_id", "proposed_text"]
                        }
                    }
                },
                "required": ["edits"]
            }),
        },
        ToolDefinition {
            name: "run_qa".into(),
            description: "Возвращает QA-находки (с учётом проектных правил исключений и резолвов) по проекту, файлу или сцене.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_id": { "type": "integer" },
                    "scene_label": { "type": "string" },
                    "include_staged": { "type": "boolean", "default": true },
                    "offset": { "type": "integer", "description": "Откуда продолжить: `next_offset` из прошлого ответа" }
                }
            }),
        },
        ToolDefinition {
            name: "resolve_qa_issue".into(),
            description: "Точечно резолвит/игнорирует Warning-находку QA для текущей ревизии строки с обязательным reason. Критические Error-коды переводятся только в needs_human_review.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "entry_id": { "type": "integer" },
                    "qa_code": { "type": "string" },
                    "action": { "type": "string", "enum": ["ignore", "resolved", "needs_human_review"] },
                    "reason": { "type": "string" }
                },
                "required": ["entry_id", "qa_code", "action", "reason"]
            }),
        },
        ToolDefinition {
            name: "upsert_qa_rule".into(),
            description: "Добавляет/обновляет проектное правило подавления Warning-QA (с чекпоинтом для отката в 1 клик). Запрещено для Error-кодов.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "qa_code": { "type": "string" },
                    "scope": { "type": "string", "enum": ["project", "file", "scene", "speaker", "block_kind"] },
                    "scope_value": { "type": "string" },
                    "pattern_type": { "type": "string", "enum": ["exact_orig", "contains_orig", "regex_orig", "glossary_term", "length_ratio", "always"] },
                    "pattern_value": { "type": "string" },
                    "reason": { "type": "string" },
                    "enabled": { "type": "boolean", "default": true }
                },
                "required": ["qa_code", "scope", "pattern_type", "pattern_value", "reason"]
            }),
        },
        ToolDefinition {
            name: "start_batch_translate".into(),
            description: "Запускает фоновый возобновляемый BatchEngine v2 (1 долгоживущий воркер на файл, с бесплатным TM pre-fill и горячим KV-кэшем или автономным агентом на файл). Можно указать режим (auto / pipeline / autonomous_agent), параллельность и профиль модели (fast / strong / same).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "file_ids": { "type": "array", "items": { "type": "integer" } },
                    "scene_labels": { "type": "array", "items": { "type": "string" } },
                    "only_untranslated": { "type": "boolean", "default": true },
                    "mode": {
                        "type": "string",
                        "enum": ["auto", "pipeline", "autonomous_agent"],
                        "description": "Режим воркеров: auto (pipeline для API, autonomous_agent для CLI), pipeline (KV-кэш пачками), autonomous_agent (1 агент на целый файл через MCP)"
                    },
                    "chunk_size": { "type": "integer", "description": "Размер пачки в строках для pipeline (10–150, по умолчанию 70)" },
                    "concurrency": { "type": "integer", "description": "Сколько файлов переводить параллельно (1–6; 0 = авто)" },
                    "prefill_tm": { "type": "boolean", "default": true, "description": "Бесплатно заполнять 100%-совпадения из Translation Memory до вызова LLM" },
                    "profile": {
                        "type": "string",
                        "enum": ["same", "fast", "strong"],
                        "description": "Профиль модели из настроек ReTR (по умолчанию fast или модель чата)"
                    },
                    "harness_id": { "type": "string", "description": "ID внешнего CLI/ACP harness'а (напр. codex, claude_code, antigravity, opencode, pi — если разрешено в Настройках)" },
                    "endpoint_id": { "type": "string", "description": "ID настроенного API-эндпоинта (если разрешено в Настройках)" },
                    "model": { "type": "string", "description": "ID модели в выбранном эндпоинте или harness'е (если разрешено в Настройках)" }
                }
            }),
        },
        ToolDefinition {
            name: "spawn_subagent".into(),
            description: "Запускает изолированного субагента в дочерней сессии с полным доступом к MCP-инструментам перевода/Библии/QA. По умолчанию (background: true) стартует в фоне без блокировки — можно запускать сколько угодно субагентов параллельно.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "Короткий заголовок задачи субагента (напр. «Перевод сцены day1»)" },
                    "task": { "type": "string", "description": "Чёткое задание для субагента (file_id, scene_label, требования и ожидаемый отчёт)" },
                    "background": {
                        "type": "boolean",
                        "default": true,
                        "description": "Если true (по умолчанию), запускает субагента в фоне без блокировки чата. Если false — дождаться завершения и вернуть результат сразу."
                    },
                    "profile": {
                        "type": "string",
                        "enum": ["same", "fast", "strong"],
                        "description": "Профиль модели из настроек ReTR: fast (быстрая), strong (сильная) или same (как в текущем чате)"
                    },
                    "harness_id": { "type": "string", "description": "ID внешнего CLI/ACP harness'а (напр. codex, claude_code, antigravity, opencode, pi — если разрешено пользователем в Настройках)" },
                    "endpoint_id": { "type": "string", "description": "ID настроенного API-эндпоинта (если разрешено пользователем в Настройках)" },
                    "model": { "type": "string", "description": "ID модели (если разрешено пользователем в Настройках)" }
                },
                "required": ["title", "task"]
            }),
        },
        ToolDefinition {
            name: "subagent_status".into(),
            description: "Проверяет статус и итоговый ответ фонового субагента (или возвращает список всех субагентов проекта, если session_id не передан).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "integer", "description": "ID дочерней сессии субагента (опционально — без него вернёт список всех субагентов)" }
                }
            }),
        },
        ToolDefinition {
            name: "cancel_subagent".into(),
            description: "Останавливает запущенного фонового субагента по его session_id (только дочерние сессии с kind == \"subagent\").".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "session_id": { "type": "integer", "description": "ID дочерней сессии субагента для остановки" }
                },
                "required": ["session_id"]
            }),
        },
    ]
}
