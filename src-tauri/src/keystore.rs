//! Хранение API-ключей: OS keychain (сервис `retr`,
//! аккаунт = provider). Ключ никогда не пишется в JSON и не логируется.
//! `MemoryKeyStore` — для тестов и сред без secret-хранилища.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::AppError;
use crate::lock;

pub const KEYRING_SERVICE: &str = "retr";

/// Известные провайдеры (id стабильны).
pub const PROVIDERS: &[&str] = &["gemini", "openai_compat"];

pub fn is_known_provider(id: &str) -> bool {
    PROVIDERS.contains(&id)
}

pub trait KeyStore: Send + Sync {
    fn set(&self, provider: &str, key: &str) -> Result<(), AppError>;
    /// `None` — ключ отсутствует.
    fn get(&self, provider: &str) -> Result<Option<String>, AppError>;
    fn delete(&self, provider: &str) -> Result<(), AppError>;
}

/// Маска ключа для статуса: `...abcd` (для ключей ≤4 символов — `****`, чтобы не светить ключ).
pub fn mask_key_tail(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() > 4 {
        format!("...{}", chars[chars.len() - 4..].iter().collect::<String>())
    } else {
        "****".to_string()
    }
}

/// OS keychain: Windows Credential Manager / Secret Service / Keychain.
pub struct SystemKeyStore;

impl SystemKeyStore {
    fn entry(provider: &str) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(KEYRING_SERVICE, provider)
            .map_err(|e| AppError::Internal(format!("keyring unavailable: {e}")))
    }
}

impl KeyStore for SystemKeyStore {
    fn set(&self, provider: &str, key: &str) -> Result<(), AppError> {
        Self::entry(provider)?
            .set_password(key)
            .map_err(|e| AppError::Internal(format!("failed to store API key: {e}")))
    }

    fn get(&self, provider: &str) -> Result<Option<String>, AppError> {
        match Self::entry(provider)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AppError::Internal(format!("failed to read API key: {e}"))),
        }
    }

    fn delete(&self, provider: &str) -> Result<(), AppError> {
        match Self::entry(provider)?.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AppError::Internal(format!("failed to delete API key: {e}"))),
        }
    }
}

/// In-memory хранилище (тесты).
#[derive(Default)]
pub struct MemoryKeyStore {
    keys: Mutex<HashMap<String, String>>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl KeyStore for MemoryKeyStore {
    fn set(&self, provider: &str, key: &str) -> Result<(), AppError> {
        lock(&self.keys).insert(provider.to_string(), key.to_string());
        Ok(())
    }

    fn get(&self, provider: &str) -> Result<Option<String>, AppError> {
        Ok(lock(&self.keys).get(provider).cloned())
    }

    fn delete(&self, provider: &str) -> Result<(), AppError> {
        lock(&self.keys).remove(provider);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_tail_last_four() {
        assert_eq!(mask_key_tail("AIzaSyD-abcdef1234"), "...1234");
        assert_eq!(mask_key_tail("abcd"), "****");
        assert_eq!(mask_key_tail("ab"), "****");
        assert_eq!(mask_key_tail("ключ-1234"), "...1234");
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryKeyStore::new();
        assert_eq!(store.get("gemini").unwrap(), None);
        store.set("gemini", "secret").unwrap();
        assert_eq!(store.get("gemini").unwrap().as_deref(), Some("secret"));
        store.delete("gemini").unwrap();
        assert_eq!(store.get("gemini").unwrap(), None);
        // удаление отсутствующего — не ошибка
        store.delete("gemini").unwrap();
    }

    #[test]
    fn known_providers() {
        assert!(is_known_provider("gemini"));
        assert!(is_known_provider("openai_compat"));
        assert!(!is_known_provider("ollama"));
        assert!(!is_known_provider("unknown"));
    }
}
