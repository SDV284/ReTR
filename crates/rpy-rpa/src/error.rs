//! Ошибки чтения/распаковки RPA.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RpaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("not an RPA archive: {0}")]
    NotAnArchive(String),
    #[error("unsupported pickle opcode in RPA header: {0}")]
    UnsupportedHeader(String),
    #[error("corrupt RPA archive: {0}")]
    Corrupt(String),
}
