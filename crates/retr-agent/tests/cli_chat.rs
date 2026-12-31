//! Разговор с внешним CLI переживает остановку, сбой, пропажу сессии и смену подключения.
//! Программу заменяет `fake_cli.js`, поэтому нужен только Node.js.
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use retr_agent::harness::{set_harness_profiles_base_dir, HarnessKind, HarnessProfile};
use retr_agent::inbox::{Inbox, QueuedMessage};
use retr_agent::{
    list_harness_models, read_saved_harness_models, AgentError, AgentEvent, ExternalHarnessRunner,
};
use retr_mcp::McpService;
use retr_project::{CliSessionRow, ProjectDb};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("retr-cli-chat-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        set_harness_profiles_base_dir(dir.join("profiles"));
        dir
    })
}

struct Chat {
    dir: PathBuf,
    db: ProjectDb,
    id: i64,
    claude: HarnessProfile,
    codex: HarnessProfile,
}

impl Chat {
    fn new(name: &str) -> Self {
        let dir = root().join(name);
        fs::create_dir_all(&dir).unwrap();
        let script = include_str!("fake_cli.js");
        let profile = |kind, exe: &str| {
            let mut p = HarnessProfile::from_kind(kind, format!("{name}-{exe}"), exe);
            #[cfg(windows)]
            let path = {
                fs::write(dir.join("fake_cli.js"), script).unwrap();
                let path = dir.join(format!("{exe}.cmd"));
                fs::write(&path, "@node \"%~dp0\\fake_cli.js\" %*\r\n").unwrap();
                path
            };
            #[cfg(unix)]
            let path = {
                use std::os::unix::fs::PermissionsExt;
                let path = dir.join(exe);
                fs::write(&path, script).unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
                path
            };
            p.binary_override = Some(path.to_string_lossy().into_owned());
            p
        };
        let db = ProjectDb::open(&dir.join("project.db")).unwrap();
        let id = db
            .create_chat_session("t", "main", None, None, None, None, None, None)
            .unwrap()
            .id;
        Self {
            claude: profile(HarnessKind::ClaudeCode, "claude"),
            codex: profile(HarnessKind::Codex, "codex"),
            dir,
            db,
            id,
        }
    }

    async fn turn(
        &self,
        mode: &str,
        profile: &HarnessProfile,
        prompt: &str,
        retry: Option<i64>,
    ) -> Result<String, AgentError> {
        self.turn_with(mode, profile, prompt, retry, Inbox::default())
            .await
    }

    async fn turn_with(
        &self,
        mode: &str,
        profile: &HarnessProfile,
        prompt: &str,
        retry: Option<i64>,
        inbox: Inbox,
    ) -> Result<String, AgentError> {
        fs::write(self.dir.join("mode.txt"), mode).unwrap();
        let path = self.dir.join("project.db");
        let (tx, mut rx) = mpsc::channel(64);
        let cancel = CancellationToken::new();
        // «Стоп» нажимают, когда агент уже начал отвечать.
        let stop = (mode == "hang").then(|| cancel.clone());
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if let (AgentEvent::TextDelta { .. }, Some(stop)) = (ev, &stop) {
                    stop.cancel();
                }
            }
        });
        tokio::time::timeout(
            Duration::from_secs(30),
            ExternalHarnessRunner::run_chat_turn(
                &path,
                None,
                Arc::new(McpService::from_db_path(path.clone())),
                profile.clone(),
                None,
                None,
                None,
                self.id,
                prompt.into(),
                Vec::new(),
                retry,
                inbox,
                tx,
                cancel,
            ),
        )
        .await
        .expect("ход завис")
    }

    fn calls(&self) -> Vec<Value> {
        fs::read_to_string(self.dir.join("calls.jsonl"))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Какую сессию продолжал последний запуск и какой текст он получил.
    fn last_call(&self) -> (Option<String>, String) {
        let call = self.calls().pop().unwrap();
        let text = call["prompt"].as_str().unwrap().to_string();
        (call["resumed"].as_str().map(ToString::to_string), text)
    }

    fn last_user_message(&self) -> i64 {
        let messages = self.db.list_chat_messages(self.id).unwrap();
        messages.iter().rfind(|m| m.role == "user").unwrap().id
    }

    fn session(&self, profile: &HarnessProfile) -> Option<CliSessionRow> {
        self.db.get_cli_session(self.id, &profile.id).unwrap()
    }
}

#[tokio::test]
async fn model_list_is_saved_and_a_silent_codex_is_an_error() {
    let chat = Chat::new("models");
    let mode = |mode: &str| fs::write(chat.dir.join("mode.txt"), mode).unwrap();
    let saved = || read_saved_harness_models(&chat.codex.id);

    // Раньше здесь подставлялись модели, которых у Codex давно нет.
    mode("crash");
    let err = list_harness_models(&chat.codex).await.unwrap_err();
    assert!(err.contains("Codex не отдал список"), "{err}");
    assert_eq!(saved(), None);

    mode("models");
    let models = list_harness_models(&chat.codex).await.unwrap();
    assert_eq!(models[0].display_name.as_deref(), Some("GPT New"));
    assert_eq!(saved(), Some(models.clone()));

    mode("crash");
    assert!(list_harness_models(&chat.codex).await.is_err());
    assert_eq!(saved(), Some(models), "сбой не стирает прошлый список");
}

#[tokio::test]
async fn stop_and_retry_keep_the_session() {
    let chat = Chat::new("stop");
    let res = chat.turn("hang", &chat.claude, "первый", None).await;
    assert!(matches!(res, Err(AgentError::Cancelled)), "{res:?}");
    assert_eq!(
        chat.session(&chat.claude).unwrap().external_session_id,
        "claude-1"
    );

    chat.turn("ok", &chat.claude, "второй", None).await.unwrap();
    assert_eq!(chat.last_call(), (Some("claude-1".into()), "второй".into()));

    let again = Some(chat.last_user_message());
    chat.turn("ok", &chat.claude, "", again).await.unwrap();
    let (resumed, prompt) = chat.last_call();
    assert_eq!(resumed.as_deref(), Some("claude-1"));
    assert!(prompt.ends_with("второй"), "{prompt}");

    let res = chat.turn("hang", &chat.codex, "третий", None).await;
    assert!(matches!(res, Err(AgentError::Cancelled)), "{res:?}");
    assert_eq!(
        chat.session(&chat.codex).unwrap().external_session_id,
        "codex-4"
    );
}

#[tokio::test]
async fn unfinished_answer_is_an_error() {
    let chat = Chat::new("crash");
    for profile in [&chat.claude, &chat.codex] {
        let err = chat
            .turn("crash", profile, "вопрос", None)
            .await
            .unwrap_err();
        let err = err.to_string();
        assert!(
            err.contains("оборвал ответ") && err.contains("код 3"),
            "{err}"
        );
    }
    let messages = chat.db.list_chat_messages(chat.id).unwrap();
    assert!(messages.iter().all(|m| m.role == "user"));
}

#[tokio::test]
async fn lost_session_is_replaced_by_a_new_one_with_history() {
    let chat = Chat::new("lost");
    for profile in [&chat.claude, &chat.codex] {
        chat.turn("ok", profile, "ВОПРОС-1", None).await.unwrap();
        let old = chat.session(profile).unwrap().external_session_id;

        let answer = chat.turn("lost", profile, "ВОПРОС-2", None).await.unwrap();
        assert!(answer.contains("не нашлась"), "{answer}");
        let (resumed, prompt) = chat.last_call();
        assert_eq!(resumed, None);
        assert!(prompt.contains("ВОПРОС-1") && prompt.contains("answer-"));
        assert!(prompt.ends_with("ВОПРОС-2"), "{prompt}");

        let new = chat.session(profile).unwrap().external_session_id;
        assert_ne!(new, old);
        chat.turn("ok", profile, "ВОПРОС-3", None).await.unwrap();
        assert_eq!(chat.last_call(), (Some(new), "ВОПРОС-3".into()));
    }
}

#[tokio::test]
async fn another_cli_gets_the_history_and_never_a_foreign_session() {
    let chat = Chat::new("switch");
    chat.turn("ok", &chat.claude, "для-claude", None)
        .await
        .unwrap();

    // Первый ход нового CLI сорвался: следующий продолжает его собственную сессию.
    chat.turn("fail", &chat.codex, "для-codex", None)
        .await
        .unwrap_err();
    let (resumed, prompt) = chat.last_call();
    assert_eq!(resumed, None);
    assert!(prompt.contains("для-claude") && prompt.contains("answer-1"));
    chat.turn("ok", &chat.codex, "ещё", None).await.unwrap();
    assert_eq!(chat.last_call().0.as_deref(), Some("codex-2"));

    // Вернулись к Claude: он помнит начало и получает только пропущенное.
    chat.turn("ok", &chat.claude, "снова claude", None)
        .await
        .unwrap();
    let (resumed, prompt) = chat.last_call();
    assert_eq!(resumed.as_deref(), Some("claude-1"));
    assert!(prompt.contains("для-codex") && prompt.contains("answer-3"));
    assert!(!prompt.contains("для-claude"), "{prompt}");
}

#[tokio::test]
async fn deleted_messages_are_forgotten_by_the_cli_too() {
    let mut chat = Chat::new("rewind");
    let claude = chat.claude.clone();
    chat.turn("ok", &claude, "ОСТАНЕТСЯ", None).await.unwrap();
    chat.turn("ok", &claude, "УДАЛЯТ", None).await.unwrap();
    let id = chat.last_user_message();
    chat.db
        .delete_chat_message_from(chat.id, id, false)
        .unwrap();

    chat.turn("ok", &claude, "дальше", None).await.unwrap();
    let (resumed, prompt) = chat.last_call();
    assert_eq!(resumed, None);
    assert!(prompt.contains("ОСТАНЕТСЯ") && !prompt.contains("УДАЛЯТ"));
}

#[tokio::test]
async fn message_sent_during_a_turn_is_read_between_steps() {
    for (name, codex) in [("steer", false), ("steer-codex", true)] {
        message_is_read_between_steps(name, codex).await;
    }
}

async fn message_is_read_between_steps(name: &str, codex: bool) {
    let chat = Chat::new(name);
    let profile = if codex { &chat.codex } else { &chat.claude };
    let inbox = Inbox::open();
    let queued = |id: &str, text: &str| QueuedMessage {
        id: id.into(),
        text: text.into(),
        attachments: Vec::new(),
    };
    inbox.push(queued("a", "УТОЧНЕНИЕ"));
    inbox.push(queued("b", "ЕЩЁ"));
    let answer = chat
        .turn_with("step", profile, "ЗАДАНИЕ", None, inbox.clone())
        .await
        .unwrap();
    assert_eq!(answer, "read: УТОЧНЕНИЕ\n\nЕЩЁ");
    assert!(!inbox.push(queued("c", "поздно")));

    let rows = chat.db.list_chat_messages(chat.id).unwrap();
    let short: Vec<_> = rows
        .iter()
        .map(|m| (m.role.as_str(), m.content.as_str()))
        .collect();
    assert_eq!(
        short,
        [
            ("user", "ЗАДАНИЕ"),
            ("assistant", "answer-1"),
            ("user", "УТОЧНЕНИЕ"),
            ("user", "ЕЩЁ"),
            ("assistant", answer.as_str()),
        ]
    );
    // Шаг, после которого сообщение прочитано, остаётся в первой части.
    let log: Value = serde_json::from_str(rows[1].tool_calls_json.as_ref().unwrap()).unwrap();
    assert_eq!(log["continues"], true);
    assert_eq!(log["blocks"][1]["name"], "project_overview");
    // Откат к уточнению не должен задеть предложения, сделанные до него.
    assert_eq!(rows[0].run_id, rows[1].run_id);
    assert_eq!(rows[2].run_id, rows[4].run_id);
    assert_ne!(rows[1].run_id, rows[2].run_id);

    // Сессия видела весь разговор: повторять его в следующем запросе незачем.
    chat.turn("ok", profile, "ДАЛЬШЕ", None).await.unwrap();
    assert_eq!(chat.last_call().1, "ДАЛЬШЕ");
}

#[tokio::test]
async fn antigravity_reads_a_message_between_steps_or_leaves_it_in_the_chat() {
    for (mode, expected) in [
        ("step", vec!["user", "assistant", "user", "assistant"]),
        ("refuse", vec!["user", "assistant"]),
    ] {
        let chat = Chat::new(&format!("agy-{mode}"));
        let mut agy = HarnessProfile::from_kind(HarnessKind::Antigravity, "agy-fake", "Agy");
        agy.binary_override = chat.claude.binary_override.clone();
        let inbox = Inbox::open();
        inbox.push(QueuedMessage {
            id: "a".into(),
            text: "УТОЧНЕНИЕ".into(),
            attachments: Vec::new(),
        });
        let answer = chat
            .turn_with(mode, &agy, "ЗАДАНИЕ", None, inbox)
            .await
            .unwrap();
        let rows = chat.db.list_chat_messages(chat.id).unwrap();
        let roles: Vec<_> = rows.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, expected, "{mode}");
        if mode == "step" {
            assert_eq!(rows[1].content, "answer-1");
            assert_eq!(rows[2].content, "УТОЧНЕНИЕ");
            assert_eq!(answer, "read: УТОЧНЕНИЕ");
        } else {
            assert_eq!(answer, "answer-1read: ");
        }
    }
}
