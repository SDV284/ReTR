# TODO.md — Дорожная карта и бэклог ReTR

Актуальная архитектура и инварианты описаны в [RETR_ARCH.md](RETR_ARCH.md).
Ветка разработки — `dev`; `main` — чистая релизная ветка (`--no-ff` мерджи из `dev` и теги `v*`).

---

## 1. Блокеры и полировка к `ReTR v1.0.0`

### Результаты ревью беты от 12 декабря 2026

- [x] **P0 · R1** Разделить данные языков (`.retr/langs/<lang>/project.db` + автоматическая миграция из `beta.1` с сохранением резервной копии) и защитить несинхронизированные правки при повторном импорте.
- [x] **P0 · R2** Не снимать признак несохранённых изменений, если при экспорте потеряно соответствие реплик (`skipped_entries` + баннер перехода в Workbench).
- [x] **P0 · R3** Сохранить более поздние ручные изменения при откате чекпоинта (`E_CONFLICT`) и синхронизировать TM.
- [x] **P1 · R4** Проверять полноту ответов, учитывать ошибки воркеров в итоговом статусе батча, поддерживать повтор незавершённых частей (API / Harness / `autonomous_agent`) и восстанавливать прерванные `running`-батчи после перезапуска.
- [x] **P1 · R5** Явно показывать и проверять область массовых действий в Workbench (`staged_ids`, `scene_label_is_null`, защита от гонок переключения файлов).
- [x] **P1 · R6** Сохранять активный черновик перед Sync, оставлять окно открытым при ошибке/конфликте/пропуске Sync, защитить автосборку Библии и конкурентное переключение проекта/языка.
- [x] **P2 · R7** Измерить нагрузку Workbench на синтетическом проекте 50 000 строк / 20 файлов и устранить лишние перезагрузки на `batch_progress` с сохранением ввода и прокрутки.

### Фронтенд · Первый запуск и настройки

- [ ] **UI-1** Исправить выбор активного подключения, удаление профилей и поведение при ошибках сохранения.
- [ ] **UI-2** Объединить подключение из мастера и настроек, разделить маршруты CLI, API, локального сервера и ручного перевода.
- [ ] **UI-3** Перегруппировать настройки, унифицировать формы, клавиатурную навигацию и локализацию.
- [ ] **UI-4** Проверить первый запуск и повторное открытие в настольной сборке на разных размерах окна.

### 1.1. Агент, MCP и UX
- [x] **16-й MCP-инструмент `cancel_subagent(session_id)`:** разрешить основному агенту останавливать зависших/лишних фоновых субагентов (строго `kind == "subagent"`) через отмену `CancellationToken` и обновление статуса в БД/UI.
- [x] **Стабильный порядок проектов в сайдбаре:** при переключении между проектами не переставлять активный проект наверх `recent_projects` (обновлять только метаданные/время без скачков списка).

### 1.2. Внешние харнессы и лимиты аккаунтов
- [x] **Стабильная поддержка OpenCode (ACP, проверено на OpenCode 2.3.2):** переведён в основные CLI-подключения (в «Экспериментальных» остаётся `pi`); ACP без `--standalone`, каталог моделей (`api model.list`), проверка авторизации (`auth list`), строгая верификация модели и уровня рассуждений до генерации, возобновление сессий и изоляция профиля/переменных окружения.
- [x] **Живые лимиты Codex и Claude Code до первого хода в чате:**
  - Codex: получать квоты сразу после авторизации (через `codex app-server` `account/rateLimits/read` до создания rollout-файла);
  - Claude Code: официальный `claude auth status --json` определяет авторизацию и тариф (`Pro`/`Max`/`Team`) до первого хода + понятная подсказка, что живые % квот CLI отдаёт вместе с ответом модели (и сохранение всех окон 5ч + 7д без перезаписи).
- [x] **Разделение отображения лимитов:** в `FloatingHud` показывать только лимиты текущего активного харнесса, а сводку по всем подключённым аккаунтам вынести в отдельную модалку по кнопке (`QuotasModal.tsx`).

### 1.3. UX автообновления (`frontend/src/updates.ts` + `SettingsDrawer.tsx`)
- [x] Ненавязчивый бейдж **`↑ vX.Y.Z`** в `TitleBar` / `FloatingHud` после тихой проверки при старте (вместо немедленного модального окна).
- [x] Модалка обновления (`UpdateModal.tsx`) с Changelog (`update.body`), кнопкой **«Пропустить эту версию»** (`skipped_update_version`) и прогресс-баром скачивания (`Started` / `Progress` / `Finished`).
- [x] Вернуть тумблер **«Проверять обновления при запуске»** (`check_updates_on_start`) в `SettingsDrawer.tsx`.

### 1.4. Релизный конвейер `v1.0.0` (1 канал Stable: Windows + Linux + macOS Apple Silicon)
- [x] Переименовать GitHub-репозиторий `SDV284/rpyedit` → `SDV284/ReTR` и обновить `plugins.updater.endpoints`, `bundle.homepage` в `src-tauri/tauri.conf.json`, `repository` в `Cargo.toml`.
- [x] Переписать корневой `README.md` под ReTR (с пометкой про чистую установку относительно `rpyEdit v0.99.0`), оформить GitHub `description` и `topics`.
- [x] Добавить скрипт `scripts/bump-version.{ps1,sh}` для синхронного обновления версии в `Cargo.toml`, `src-tauri/tauri.conf.json`, `frontend/package.json`.
- [x] Завести `CHANGELOG.md` и подставлять секцию текущей версии в `releaseBody` в `.github/workflows/release.yml` (плюс автоопределение `prerelease` для тегов с `-`).
- [~] Выпуск `v1.0.0-beta.2` (Draft Pre-release из `dev` после исправлений R1–R7, Studio 02/03 и OpenCode 2.3.2); затем финальный мердж `dev` → `main` (`--no-ff`) и тег `v1.0.0`.

---

## 2. Следующий релиз — `ReTR v1.1.0+`

- [ ] **Интеграция с Ren'Py SDK / рантаймом игры:**
  - `▶ Run Game` на целевом языке (`RENPY_LANGUAGE=<lang>`) с живым логом `stdout/stderr`;
  - `Jump to Label` (временный dev-хук `game/tl/<lang>/zz_retr_dev.rpy`, удаляется при релизном экспорте);
  - `Hot Reload` при `Sync to tl/`;
  - запуск штатного `renpy lint` с парсингом ошибок/предупреждений в общую панель QA;
  - Tier-2 `Generate Translations` через установленный SDK (с `retr-unrpyc --generate-tl` как встроенным fallback).
- [ ] **Вкладка Fan / Mod Prep:**
  - сканер непереводимого хардкода по AST (`screen`, `Character`, `define`, `renpy.notify`);
  - безопасная обёртка выбранных литералов в `_("...")` через `rpy-core` с бэкапом в `.retr/backups/`;
  - обратимый `game/tl/<lang>/zz_retr_bootstrap.rpy` (принудительный `config.language` + шрифтовой override под кириллицу/целевой алфавит).

---

## 3. Технический долг и устойчивость (после `v1.0.0`)

- [ ] **Декомпозиция мегафайлов (>1.5k LOC):**
  - `crates/retr-agent/src/harness/mod.rs` (~3.5k LOC) → разбить на `profile.rs`, `detect.rs`, `auth.rs`, `models.rs`, `quotas.rs`;
  - `crates/retr-agent/src/harness/runner.rs` (~2.1k LOC) → разбить по драйверам (`acp.rs`, `claude.rs`, `codex.rs`, `pi.rs`);
  - `crates/retr-agent/src/batch.rs` (~2.4k LOC) → отделить планировщик чанков, `ApiBatchWorker` и `HarnessBatchWorker`;
  - `src-tauri/src/commands/agent.rs` (~2.5k LOC) → разбить на `endpoints.rs`, `harnesses.rs`, `chat.rs`, `batch.rs`, `qa_rules.rs`;
  - `frontend/src/store/retr.ts` (~2.6k LOC) → разбить на слайсы (`projectSlice`, `entriesSlice`, `chatSlice`, `harnessesSlice`, `batchSlice`);
  - `frontend/src/components/settings/SettingsDrawer.tsx` (~1.8k LOC) → разбить по вкладкам.
- [x] **Golden-тесты `sidecar/unrpyc/tl_gen.py`:** `sidecar/tests` сверяет `tl_id`, блоки и строки с эталонным выводом Ren'Py 7.8/8.3/8.6.
- [ ] **OS-уровень песочницы для внешних CLI (опциональный слой 3):** Windows Restricted Token / Job Object, Linux `bwrap` / Landlock, macOS `sandbox-exec`.
- [ ] **Supply-chain гигиена CI/Release:** закрепить GitHub Actions по commit SHA и зафиксировать версию PyInstaller в `sidecar/build/build.{ps1,sh}`.
- [ ] **Ротация логов `retr.log`** (сейчас файл перезаписывается при каждом запуске) и передача MCP bearer-токена Codex через временный config/env вместо аргумента командной строки.
