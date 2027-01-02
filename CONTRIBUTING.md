# CONTRIBUTING — ReTR

Спасибо за интерес к проекту! Ниже собраны основные правила разработки и релиза.

## Стек и окружение

- **Rust stable** (версия зафиксирована в `rust-toolchain.toml`), cargo workspace: `crates/*`, `src-tauri`.
- **Node.js 22+ LTS**; фронтенд в `frontend/` (React 18 + TypeScript strict + Vite + Vitest).
- **Python 3.12 + PyInstaller** — только для сборки sidecar `retr-unrpyc`.
- **Windows PowerShell 5.1:** PowerShell-скрипты (`sidecar/build/build.ps1`, `scripts/bump-version.ps1`) должны быть строго ASCII (кириллица без BOM ломает парсер PS 5.1).

## Подготовка

```bash
npm --prefix frontend install
npx --prefix frontend tauri dev
```

## Процесс

- Ветки: `dev` — основная ветка разработки; `main` — чистая релизная ветка (`--no-ff` мерджи из `dev` для стабильных релизов).
- Коммиты: Conventional Commits (`feat(mcp): …`, `fix(harness): …`, `docs: …`).
- Общее устройство программы и правила, которые нельзя нарушать, описаны в [docs/ARCH.md](docs/ARCH.md).

## Проверки перед коммитом

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

npm --prefix frontend run typecheck
npm --prefix frontend run lint
npm --prefix frontend run test
npm --prefix frontend run build
```

Тесты с настоящими CLI отключены по умолчанию (`#[ignore]`): им нужна установленная программа, а некоторым — вход или сеть. Требования указаны в самом тесте. Запуск на примере Codex:

```bash
cargo test -p retr-agent --test codex -- --ignored --nocapture
```

## Ключевые архитектурные правила

- **IPC:** строго `snake_case` целиком (`#[tauri::command(rename_all = "snake_case")]`), зеркалирование типов Rust в `frontend/src/api/types.ts`.
- **Два языка:** у каждой новой надписи интерфейса и каждого сообщения Rust для пользователя должен быть английский перевод в `frontend/src/i18n/en.json` или `backend.en.json`. Забытые и лишние ключи находит `i18n.test.ts`.
- **Безопасность:** `unsafe_code = "forbid"`, API-ключи хранятся только в системном keyring, профили внешних CLI-харнессов изолированы в каталоге приложения без чтения OAuth-секретов пользователя.
- **Lossless `rpy-core`:** нераспознанные и нетронутые строки сохраняются байт-в-байт (включая смешанные LF/CRLF и escape-последовательности).
- **Анти-читинг QA:** критические `Error`-нарушения не могут быть подавлены агентом.

## Ночные сборки

Каждую ночь `.github/workflows/nightly.yml` проверяет, есть ли в `dev` новые коммиты, прогоняет тесты и публикует отдельный релиз `nightly-<дата>.<номер>`. Релиз `nightly` хранит только `latest.json` для автообновления, удалять его нельзя. Расписание GitHub берёт `nightly.yml` из `main`, поэтому изменения этого файла нужно переносить и туда.

## Релиз

1. Синхронно обновить версию во всех манифестах:
   ```powershell
   pwsh -File scripts/bump-version.ps1 1.0.0
   ```
   (или `bash scripts/bump-version.sh 1.0.0` на Linux).
2. Добавить секцию `## [1.0.0]` в `CHANGELOG.md` — `release.yml` автоматически подставит её в описание GitHub Release и в `notes` для Tauri Updater (`latest.json`).
3. Запушить тег `v<версия>` — workflow `.github/workflows/release.yml` соберёт бандлы (Windows NSIS, Linux deb/rpm/AppImage) и создаст Draft Release (теги с `-` автоматически помечаются как `Pre-release`).
4. Артефакты обновлений подписываются секретами `UPDATER_PRIVATE_KEY` / `UPDATER_PRIVATE_KEY_PASSWORD` (публичный ключ в `src-tauri/tauri.conf.json`).
5. После проверки черновика — опубликовать релиз на GitHub.
