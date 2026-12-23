//! Чтение и распаковка архивов Ren'Py RPA-2.0/RPA-3.0.
//!
//! Модули (Фаза 3): [`error`], [`header`] (заголовок + индекс), [`pickle_subset`]
//! (подмножество pickle для индекса), [`extract`] (извлечение на диск).

pub mod error;
pub mod extract;
pub mod header;
pub mod pickle_subset;
pub mod testutil;

pub use error::RpaError;
pub use extract::{extract_archive, extract_archive_to, is_extracted, marker_path, ExtractReport};
pub use header::{open_archive, RpaEntry, RpaHeader, RpaSegment, RpaVersion};
pub use pickle_subset::Value;
