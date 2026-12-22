# RETR_ARCH.md — Архитектурная спецификация ReTR

> **ReTR** — *Integrated Translation Environment (ITE) for Ren'Py*.
> AI-native десктопная среда перевода визуальных новелл на стеке **Rust (Tauri v2) + SQLite WAL/FTS5 + React/TypeScript**: `tl`-конвейер из AST `.rpyc`, двухслойная проектная БД с Review/Merge и чекпоинтами, детерминированный QA-линтер, локальный MCP-сервер (16 инструментов) и единая панель агента поверх встроенных API Endpoints и внешних CLI/ACP-харнессов.

Операционный бэклог и дорожная карта релизов вынесены отдельно в [TODO.md](TODO.md).
Историческая документация `rpyEdit 0.99` сохранена в git-теге `v0.99.0`.

---

## 1. Позиционирование и инженерные инварианты

### 1.1. Идентификаторы продукта
- **Display-имя:** `ReTR` (*Integrated Translation Environment for Ren'Py*).
- **Внутренние идентификаторы:** `retr`, bundle id `com.retr.app`, keyring service `retr`, лог-файл `retr.log`, sidecar `retr-unrpyc` (env `RETR_UNRPYC_BIN`).
- **Служебный каталог проекта:** `<game_root>/.retr/`:
  - `langs/<lang>/project.db` — изолированная SQLite БД для каждого целевого языка (WAL + FTS5) + маркер последнего языка `last_lang` (legacy `.retr/project.db` из `beta.1` мигрирует автоматически с сохранением оригинала как бэкапа);
  - `cache/` — изолированная распаковка `.rpa` и `context.json` из AST (папка `game/` самой игры не замусоривается декомпилятами);
  - `sandbox/session-<id>/` — пустой рабочий каталог для запуска внешних CLI-харнессов.
- **Профили внешних CLI:** `<app_config>/harness-profiles/<profile_id>/` — полная изоляция авторизации и конфигурации каждого подключения от системных CLI пользователя.

### 1.2. Пять нерушимых инвариантов
1. **`tl`-only перевод:** вся локализация ведётся в каноническом формате `game/tl/<lang>/*.rpy`.
2. **Rust + SQLite — единственный источник истины:** ни встроенный агент, ни внешний harness **не редактируют `.rpy`-файлы напрямую**. Запись на диск идёт исключительно через `retr-project::export` поверх lossless-слоя `rpy-core` (с `disk_sha256`-проверкой и `tl_id`-сопоставлением).
3. **Двухслойное состояние без тихих перезаписей:** рабочая версия (`entries` с монотонным `rev`) и буфер предложений (`staged_edits` с `base_rev`, поддержкой конкурирующих вариантов и детектом `stale`-конфликтов) разделены. Техническая валидность (`qa_status`) и литературная вычитка (`review_status`: `draft` ≠ `approved`) строго разделены.
4. **Единый MCP-контракт и единый `BatchEngine v2`:** встроенный `API Endpoint` и внешние CLI/ACP-харнессы работают через один и тот же `retr-mcp` и поддерживаются как в интерактивном чате, так и в возобновляемом файловом батч-переводе.
5. **Официальные протоколы и zero-secret-scraping (§7.4):** ReTR никогда не извлекает OAuth-токены чужих подписок и не проксирует их в сторонние API; внешние харнессы запускаются исключительно через официальные немодифицированные бинарники пользователя.

---

## 2. Карта workspace и слоёв

```
┌────────────────────────────────────────────────────────────────────────────┐
│  Frontend (React 18 + TypeScript + Zustand + TanStack Virtual)             │
│  • StartPage, Carbon / Index / Obsidian / System, значок (auto/палитры)    │
│  • Режим 1: Agent Focus (ProjectsSidebar + AgentView + AgentSubagentsPanel)│
│  • Режим 2: ITE Workbench (Files/Scenes + Virtualized Table + Inline Diff  │
│             + Ctrl+K + Right Chat/Inspector + BibleDrawer)                 │
│  • OnboardingWizard, SettingsDrawer, ConfirmDialog, Toasts                 │
└─────────────────────────────────────┬──────────────────────────────────────┘
                                      │ Tauri v2 IPC (snake_case + events)
┌─────────────────────────────────────┴──────────────────────────────────────┐
│  src-tauri (retr-app)                                                      │
│  • commands/{app, settings, retr, agent}.rs                                │
│  • settings.rs (атомарный JSON + бэкап corrupt), keystore.rs (OS keyring)  │
│  • jobs.rs (JobRegistry + CancellationToken), prepare.rs, sidecar.rs       │
│  • CloseRequested guard (dirty_export / active chat & batch jobs)          │
├────────────────────────────────────────────────────────────────────────────┤
│  Workspace Crates:                                                         │
│  ┌─────────────┐ ┌─────────────┐ ┌──────────────┐ ┌──────────────────────┐ │
│  │ rpy-rpa     │ │ rpy-core    │ │ retr-project │ │ retr-qa              │ │
│  │ RPA 2/3     │ │ Lossless    │ │ SQLite WAL,  │ │ [vars], {tags},      │ │
│  │ safe extract│ │ tl I/O, EOL │ │ Merge, FTS5, │ │ escapes, glossary,   │ │
│  │ (no symlink)│ │ & escapes   │ │ TM, Bible    │ │ length, LLM-artifacts│ │
│  └─────────────┘ └─────────────┘ └──────┬───────┘ └──────────┬───────────┘ │
│  ┌──────────────────────────────────────┴────────────────────┴───────────┐ │
│  │ retr-mcp (16 tools: in-process service + local HTTP MCP + stdio)      │ │
│  └──────────────────────────────────────┬────────────────────────────────┘ │
│  ┌──────────────────────────────────────┴────────────────────────────────┐ │
│  │ retr-agent                                                            │ │
│  │ • BuiltinApiDriver (rpy-ai: OpenAI-compat / Gemini / Anthropic + SSE) │ │
│  │ • BatchEngine v2 (1 воркер = 1 файл, pipeline KV-cache / agent, TM)   │ │
│  │ • ExternalHarnessRunner (Acp, ClaudeCode, Codex, PiRpc + quotas/auth) │ │
│  └───────────────────────────────────────────────────────────────────────┘ │
│  sidecar/unrpyc (Python → PyInstaller `retr-unrpyc`, батчевый запуск)      │
└────────────────────────────────────────────────────────────────────────────┘
```

| Крейт / каталог | Роль |
|---|---|
| `crates/rpy-rpa` | Нативная распаковка RPA 2.0/3.x с защищённым подмножеством pickle, проверкой containment/symlink и атомарной записью через temp-файл. |
| `crates/rpy-core` | Lossless чтение/запись `.rpy`: посимвольный escape с сохранением Ren'Py/Python-последовательностей (`\[`, `\%`, `\uXXXX`, `\xXX`, `\N{...}`, `\r`), построчные EOL (LF/CRLF) и BOM. |
| `crates/rpy-ai` | Единый `EndpointClient` (OpenAI-compatible, Google Gemini с `x-goog-api-key` + `sanitize_gemini_schema`, Anthropic с `cache_control`), SSE-стриминг, tool calls, reasoning/thinking-блоки и динамические каталоги моделей с `context_limit`. |
| `crates/retr-qa` | Синхронный детерминированный QA-линтер + движок проектных правил подавления (`Warning` only) и точечных резолвов. |
| `crates/retr-project` | SQLite WAL + FTS5 БД проекта, импорт `tl/` + `context.json`, двухслойный Merge/Conflict/Checkpoint, Библия перевода, TM, `qa_resolutions`/`qa_suppression_rules`, чат-сессии и lossless `export_tl`. |
| `crates/retr-mcp` | 16 предметных инструментов Ren'Py, in-process сервис, локальный Streamable HTTP сервер (`127.0.0.1:0` + 256-bit CSPRNG Bearer token) и `stdio`-мост. |
| `crates/retr-agent` | `BuiltinApiDriver`, `BatchEngine v2`, драйверы внешних CLI/ACP (`Acp`, `ClaudeCode`, `Codex`, `PiRpc`), автодетект, изолированная авторизация и сбор квот аккаунтов. |
| `sidecar/unrpyc` | `retr_unrpyc.py` + `tl_gen.py`: батчевая декомпиляция `.rpyc`, генерация `game/tl/<lang>/*.rpy` из AST и извлечение `.retr/cache/context.json` (`scene`/`show`/`play`/`Character`). |

---

## 3. Конвейер `tl`-only (импорт и экспорт)

1. При открытии `<game_root>` ReTR создаёт `<game_root>/.retr/` и запускает фоновую подготовку (`prepare.rs`):
   - распаковывает `.rpa` в `.retr/cache/unpacked/` (сначала RPA, затем сбор `.rpyc`, без мусора в `game/`); отметка в `.retr/cache/markers/` хранит размер и время архива, при замене или удалении архива кэш распаковки создаётся заново;
   - если проект уже индексировался, сверяет БД с диском до генерации, чтобы пустая заготовка не затёрла перевод удалённого блока;
   - запускает `retr-unrpyc` пачками (с `CREATE_NO_WINDOW` на Windows) для генерации недостающих `game/tl/<lang>/*.rpy` (merge-семантика — существующие переводы не затираются) и `.retr/cache/context.json`;
   - `retr-project::import` индексирует `tl`-файлы, привязывает AST-ремарки и `Character(...)` и вычисляет `disk_sha256`; у исчезнувшего файла он пустой, строки получают `missing_on_disk`.
   - тот же конвейер запускает «Обновить из игры» (`refreshFromGame`) для открытого проекта: сначала Sync своих правок, затем подготовка и обновление данных на месте.
2. При синхронизации (`export_tl` в `crates/retr-project/src/export.rs`):
   - сверяется `disk_sha256` файла; файл с внешним изменением (без `force_overwrite_external`), не в UTF-8 или с ошибкой записи попадает в `failed_files` и не мешает остальным;
   - сопоставление строк идёт по `tl_id` (и по `original_text` для `strings`), что защищает от сдвига строк при `force_overwrite_external = true`; несопоставленные или неоднозначные строки попадают в `skipped_entries` и не снимают `dirty_export` файла; строка, которой нет в файле, сообщается один раз, получает `missing_on_disk` и следующий Sync не блокирует;
   - модифицируются только изменённые span'ы через `rpy-core`, запись выполняется атомарно через уникальный temp-файл с запретом записи в symlink.

---

## 4. Модель данных (`.retr/langs/<lang>/project.db`) и механика Review/Merge

### 4.1. Основные таблицы SQLite (WAL, `foreign_keys = ON`)
- **`project_meta`** — `schema_version`, `game_root`, `source_lang`, `target_lang`, `style_rules_md`, `bible_write_policy`, `last_exported_at`.
- **`files`** — индекс `game/tl/<lang>/*.rpy` (`rel_tl_path`, `source_rpy_path`, `disk_sha256`, `dirty_export`).
- **`entries`** (Слой 1) — `file_id`, `order_index`, `tl_id`, `block_kind`, `scene_label`, `speaker_tag`, `original_text`, `current_text`, `rev`, `context_json`, `review_status` (`untranslated | draft | ai_reviewed | approved`), `qa_status` (`ok | warning | error`), `qa_json`, `bookmarked`, `missing_on_disk` (блок исчез из файла: перевод хранится, но не экспортируется, не входит в счётчики и пакетный перевод) + виртуальная таблица FTS5.
- **`staged_edits`** (Слой 2) — `entry_id`, `run_id`, `base_rev`, `proposed_text`, `reason`, `qa_status`, `qa_json`, `state` (`pending | accepted | rejected | superseded`).
- **`characters`**, **`glossary`** — Библия перевода (карточки персонажей с `addressing_json`, глоссарий с `forbidden_json`).
- **`checkpoints`**, **`checkpoint_deltas`**, **`bible_revisions`** — транзакционные снимки для отката в 1 клик как мерджей реплик, так и правок Библии/QA-правил (группировка изменений Библии по `run_id`).
- **`qa_resolutions`**, **`qa_suppression_rules`** — точечные резолвы (привязаны к `entry_rev`) и проектные правила подавления `Warning`.
- **`tm_entries`** — Translation Memory (нормализованный оригинал → перевод, счётчик попаданий).
- **`batch_jobs`**, **`batch_chunks`** — возобновляемая очередь массового перевода.
- **`chat_sessions`**, **`chat_messages`**, **`agent_runs`** — неограниченные основные сессии + дочерние сессии субагентов (`subagent`) и файловых воркеров (`batch_worker`), с сохранением таймлайна, `external_session_id` и телеметрии токенов/контекста.

### 4.2. Инварианты Review, Конфликтов и Merge
- **`base_rev` фиксируется при чтении:** `read_scene` / `search_entries` запоминают `last_read_rev` по `(session_key, entry_id)` на стороне `retr-mcp`. Если строка изменилась до `stage_edits` (`entries.rev > base_rev`), правка создаётся как конфликтная (`stale`) и исключается из массового мерджа.
- **Один `pending`-кандидат на `(entry_id, run_id)`:** повторная попытка внутри того же запуска переводит предыдущую в `superseded`; конкурирующие варианты (`1/N`) возникают только между разными `run_id`.
- **Разделение `Draft` и `Approved`:** массовый `Accept Clean → Draft` (`accept_scope(..., clean_only = true)`) пропускает `stale`, строки с >1 кандидатом и любые `qa_status != 'ok'`, переводя принятые строки строго в `draft`. Статус `approved` выставляет только человек.
- **Политика Библии (`bible_write_policy`):** `"checkpoint"` (правка агентом создаёт откатываемый чекпоинт) или `"read_only"` (мутации Библии агентом блокируются с `E_BLOCKED`).

---

## 5. Детерминированный QA-линтер (`crates/retr-qa`)

| Код | Severity | Проверка |
|---|---|---|
| `QA_VAR_MISMATCH` | Error | Мультимножество интерполяций `[var]` / `[var!t]` отличается от оригинала. |
| `QA_TAG_MISMATCH` | Error | Потеряны или разбалансированы Ren'Py-теги `{i}...{/i}`, `{b}`, `{color=...}`, `{w}`, `{p}`, `{nw}`, `{fast}`, `{cps=...}`. |
| `QA_ESCAPE_BROKEN` | Error | Недопустимые `\r`, битые escape-последовательности или лишние кавычки вокруг всей строки. |
| `QA_EMPTY` | Error | Пустой перевод при непустом оригинале. |
| `QA_LLM_ARTIFACT` | Warning | Мета-текст модели (*«Перевод:»*, *«Here is the translation»*, markdown-фенсы ```` ``` ````). |
| `QA_UNTRANSLATED` | Warning | Перевод совпадает с оригиналом (кроме коротких междометий/знаков). |
| `QA_GLOSSARY_MISS` | Warning | В оригинале есть термин из `glossary`, но в переводе отсутствует `target_term` или использован вариант из `forbidden`. |
| `QA_LENGTH_OVERFLOW` | Warning | Для `block_kind = 'string'` (UI) длина перевода > 2.2× оригинала. |

**Инвариант безопасности (anti-cheating guardrail):**
- `Warning`-находки агент может точечно резолвить (`qa_resolutions`, привязывается к `entries.rev` и автоматически устаревает при `rev++`) либо закрывать проектным `qa_suppression_rule` (через чекпоинт).
- Критические `Error`-находки **агент не имеет права подавлять** — попытка `ignore`/`resolved` от имени агента принудительно переводится в `needs_human_review`, а статус `error` сохраняется до явного решения человека. Проектные `qa_suppression_rules` действуют строго на `Warning`.

---

## 6. ReTR MCP Server (`crates/retr-mcp`) и изоляция харнессов

### 6.1. Инструменты (16 tools)

| Инструмент | Тип | Назначение |
|---|---|---|
| `project_overview` | read-only | Сводка проекта: языки, файлы, статусы, staged, QA, Библия. |
| `list_scenes` | read-only | Список файлов и сцен (`label`) со счётчиками и фильтрами. |
| `read_scene` | read-only | Реплики сцены + AST-ремарки + `style_rules_md` + карточки участников + релевантный глоссарий; фиксирует `last_read_rev`. |
| `search_entries` | read-only | FTS5 / regex поиск по `original` / `current` / `staged` с фильтром по спикеру. |
| `get_bible` | read-only | Чтение Библии (`rules`, `characters`, `glossary`, `qa_rules`, `all`). |
| `update_bible_rules` | write | Обновление `style_rules_md` (чекпоинт, уважает `bible_write_policy`). |
| `upsert_character` | write | Создание/обновление карточки персонажа (чекпоинт). |
| `upsert_glossary_term` | write | Добавление/обновление термина глоссария + пересчёт QA (чекпоинт). |
| `stage_edits` | write | Запись предложений в `staged_edits` с немедленным QA и детектом `stale`. |
| `run_qa` | read-only | Запуск QA по проекту/файлу/сцене (с учётом резолвов и правил). |
| `resolve_qa_issue` | write | Резолв/игнор QA-находки (`Error` → только `needs_human_review`). |
| `upsert_qa_rule` | write | Добавление/обновление проектного правила подавления `Warning` (чекпоинт). |
| `start_batch_translate` | write | Запуск фонового `BatchEngine v2` (поддерживает маршрутизацию по `profile` / `harness_id` / `endpoint_id`). |
| `spawn_subagent` | write | Запуск дочернего субагента (`background: true` по умолчанию, кросс-харнессная маршрутизация `fast`/`strong`). |
| `subagent_status` | read-only | Статус, сводка и результат запущенных дочерних субагентов. |
| `cancel_subagent` | write | Остановка запущенного фонового субагента по `session_id` (строго `kind == "subagent"`). |

### 6.2. Транспорт и изоляция внешних харнессов
- **Транспорт:** локальный Streamable HTTP (`127.0.0.1:<ephemeral_port>/mcp`) с 256-bit CSPRNG `Authorization: Bearer <token>` + `stdio`-мост (`stdio_bridge.rs`). Все инструменты помечены MCP annotations (`readOnlyHint`, `destructiveHint: false`, `openWorldHint: false`).
- **Реализованные слои изоляции (defense-in-depth):**
  1. **Нулевая утечка путей в MCP:** наружу передаются только `file_id`, `entry_id` и логические имена (`script.rpy`, `day1`); абсолютные пути игры и `.retr/` не возвращаются.
  2. **Ограничение инструментов и песочница на уровне CLI + пустой `cwd` (`.retr/sandbox/session-<id>/`):**
     - **ACP (`agy`, `opencode`):** ReTR не объявляет `fs/*` и `terminal/*` capabilities и отклоняет любые такие запросы в `session/request_permission`; для `agy` передаётся `--sandbox`; для `opencode` дополнительно изолируются `HOME`/`XDG_*`/`APPDATA`/`LOCALAPPDATA`, очищаются унаследованные переменные `OPENCODE_*` и облачные API-ключи, а явные `model`/`effort` верифицируются через `session/set_config_option` до вызова `session/prompt`.
     - **Claude Code:** `--strict-mcp-config --mcp-config <tmp> --tools ""` (все встроенные файловые/shell-инструменты отключены).
     - **Codex:** `codex exec --sandbox read-only -C <sandbox>` и `codex exec resume -c sandbox_mode="read-only"` + `approval_policy="never"` (только read-only + ReTR MCP).
     - **`pi`:** `--no-builtin-tools --no-context-files` + локальный `.pi/mcp.json`.
  3. **Integrity tripwire после хода (`detect_unauthorized_disk_edits`):** сверка `disk_sha256` файлов `game/tl/<lang>/*.rpy` до и после работы внешнего харнесса с предупреждением при обходе.
- *(Опциональный OS-уровень песочницы — Windows Restricted Token / Linux `bwrap` / macOS `sandbox-exec` — вынесен в пост-релизный бэклог в [TODO.md](TODO.md).)*

---

## 7. ИИ-подсистема: `API Endpoints`, внешние Harness'ы и `BatchEngine v2`

### 7.1. Единый `API Endpoint` (`crates/rpy-ai`)
Именованные профили `ApiEndpoint` (`OpenAiCompat`, `GeminiNative`, `Anthropic`, включая локальные Ollama / LM Studio / vLLM; ключи хранятся исключительно в OS keychain под `endpoint:<id>`):
- Пресеты в UI, динамическая загрузка каталогов моделей с реальными `context_limit` (`inputTokenLimit` / `context_length`) + ручной override.
- Расширенный `Reasoning` (`auto | off | minimal | low | medium | high | xhigh | max | ultra`) с адаптацией под протокол и стримингом блоков рассуждения (`thought` / `thinking_delta` / `reasoning_content`).
- Защита KV-кэша (строго append-only префикс + `cache_control: ephemeral` для Anthropic + метрика `cache_read`), детектор зацикливания (doom-loop), настраиваемый `agent_max_tool_turns` (до 200 или без лимита) и `/compact` + авто-компакция контекста.

### 7.2. Внешние CLI/ACP-харнессы (`crates/retr-agent/src/harness/`)
- **Поддерживаемые драйверы:** `Acp` (**Antigravity** `agy`, **OpenCode** `opencode`), `ClaudeCode` (`claude`), `Codex` (`codex`), `PiRpc` (`pi`).
- **Мульти-аккаунтность и изоляция:** свободный CRUD подключений (`HarnessProfile`), по-профильные каталоги `<app_config>/harness-profiles/<id>/`, встроенные `login`/`logout`/`status` через официальные CLI-команды, живые квоты (`retr_harness_quotas`).
- **Кросс-харнессная маршрутизация:** `ModelSlot` (`fast` / `strong`) и `subagent_allow_model_override` (по умолчанию выключен) позволяют делегировать субагентов и батчи между любыми `API Endpoint` и внешними CLI.

### 7.3. `BatchEngine v2` (`crates/retr-agent/src/batch.rs`)
- Пул параллельных долгоживущих воркеров (**1 воркер = 1 файл**, переиспользование при *Пауза → Продолжить*), дочерние транскрипты `batch_worker` в сайдбаре.
- Бесплатный **TM pre-fill** (100%-совпадения из `tm_entries`, прошедшие QA, проставляются до вызова LLM).
- Два режима (`BatchMode`):
  - `pipeline` — потоковый конвейер с горячим KV-кэшем (статичный system + Библия на файл, батчи ~70 строк, скользящее окно с учётом `pending_staged`, мягкий сброс контекста на ~55%);
  - `autonomous_agent` — автономный агент на файл поверх ReTR MCP (по умолчанию для внешних CLI).
- Авто-QA ретраи по дефектным строкам, строгий контроль полноты ответов и ошибок воркеров (`failed` вместо ложного `completed`, повтор только недостающих строк), автоматическая пауза при `rate_limit`/отмене и восстановление прерванных `running`-задач в `paused` при перезапуске.

### 7.4. Комплаенс и политика официальных интеграций (Anti-Ban / ToS)
- **Запрещено:** чтение/повторное использование OAuth-токенов или кук чужих подписок, проксирование потребительских подписок в raw-HTTP API, патчинг бинарников харнессов, подмена client-id.
- **Разрешено:** `API Endpoint` — только официальные API-ключи или локальные серверы; `External Harness` — только запуск немодифицированного официального CLI пользователя через его документированный интерфейс + стандартный MCP.

---

## 8. Интерфейс

- **Первый запуск.** До открытия проекта `StartPage` показывает выбор папки, подключения, оформление и недавние проекты. Мастер CLI вызывается вручную из настроек.
- **Оформление.** Carbon по умолчанию и Index заменяют Graphite и Paper. Старые значения `graphite` и `light` читаются без миграции. Системная тема переключается между Carbon и Index. Доступны также Obsidian, две плотности интерфейса и три варианта значка приложения (`carbon` / `index` / `obsidian` + `auto` по теме; старые `d1`–`d6` трактуются как `auto`). Анимации отключаются параметром `ui_animations` или системным предпочтением уменьшенного движения.
- **Подключения.** В `SettingsDrawer` общая сводка и отдельные фильтры API, локальных серверов и CLI. Активен ровно один источник (`active_harness_id` или `active_endpoint_id`). Формы новых подключений хранят несохранённые значения до закрытия настроек. Удаление подключения или сохранённого API-ключа требует подтверждения.
- **Единая кастомная шапка (`TitleBar`, `decorations: false`):** сворачивание левой панели, кликабельный `Wordmark` (возврат на `StartPage` без закрытия проекта), переключатель режимов `Agent / Workbench`, название проекта при свёрнутой панели, кнопки `Библия`, `Sync` (со счётчиком dirty-файлов), условный бейдж обновления, `Настройки` и кнопки окна справа. Legacy `FloatingHud` и дублирующие индикаторы в шапке не используются.
- **Режим 1 — Agent Focus (по умолчанию):** `ProjectsSidebar` (проекты, мульти-сессии, дочерние чаты субагентов, строка «Субагенты» и сгруппированные батч-задачи) + `AgentView` (стриминговый чат с Markdown + DOMPurify, сворачиваемыми шагами рассуждения/инструментов, слэш-меню `/`, редактированием/перезапуском сообщений с `RewindStagedDialog`, компактным `ModelPickerPopover` и поповером контекста/квот) + выдвижная панель `AgentSubagentsPanel`.
- **Режим 2 — ITE Workbench (`Ctrl+Shift+E`):** навигатор файлов/сцен/QA/истории + виртуализированная таблица (`EntryRowItem`) с AST-ремарками, inline-чипами тегов, inline diff (`✓ Draft` / `✓✓ Approve` / `✕` + переключатель вариантов `1/N` + бейдж `stale`), сохранным черновиком в Zustand, inline `Ctrl+K` и сворачиваемой правой панелью `Chat / Inspector / Субагенты` (`Ctrl+L`).
- **Обновления:** двухканальный Tauri v2 updater (`release` из `main` и `nightly` из `dev`; каждая ночная сборка — отдельный релиз `nightly-<дата>.<номер>`, а релиз `nightly` хранит только указатель `latest.json`) с выбором канала в `Настройки → О приложении`, `UpdateModal` и пропуском конкретной версии.
- **Глобальные горячие клавиши (`e.code`, работают в любой раскладке):** `Ctrl+Shift+E` (Agent ↔ Workbench), `Ctrl+S` (Sync в `tl/`), `Ctrl+B` (Библия), `Ctrl+L` (правая панель в Workbench), `Ctrl+K` (inline-правка в Workbench), `Ctrl+,` (Настройки).
- **Системные диалоги:** `OnboardingWizard`, `SettingsDrawer`, `BibleDrawer`, `BatchModal`, `QuotasModal`, `UpdateModal`, `RewindStagedDialog`, `ConfirmDialog` (защита от выхода при `dirty_files > 0`, несохранённых черновиках или активных задачах), `Toasts`.

---

## 9. Границы версий (`v1.0.0` vs `v1.1.0+`)

- **`v1.0.0` (текущая линия `dev` → `main`):** полный цикл `tl`-перевода (импорт `.rpa`/`.rpyc` → AST `tl` + `context.json` → SQLite Review/Merge + Библия + QA + MCP + `BuiltinApiDriver` + внешние CLI-харнессы + `BatchEngine v2` → lossless `export_tl`) + автообновление и релизные сборки Win/Linux/macOS.
- **`v1.1.0+` (запланировано после `v1.0.0`, см. [TODO.md](TODO.md)):**
  - интеграция с **Ren'Py SDK / рантаймом игры** (`Run Game`, `Jump to Label`, `Hot Reload`, `renpy lint` в панель QA, Tier-2 генерация `tl`);
  - вкладка **Fan / Mod Prep** (сканер непереводимого хардкода, безопасная обёртка в `_()` с бэкапом, обратимый `zz_retr_bootstrap.rpy` для активации языка и шрифтов).
