//! Lightweight, thread-safe (`Send + Sync`), read-only MDict (`.mdx` / `.mdd`)
//! v1.2 & v2.0 reader.

pub mod block;
pub mod error;
pub mod header;
pub mod html;
pub mod io;
pub mod reader;
pub mod sort_key;

pub use error::{MdxError, Result};
pub use header::{ContentType, DbHeader, Version};
pub use html::MdxHtmlRewriter;
pub use reader::{BlockCache, DictFileReader, KeyEntry, MddReader, MdxReader};
