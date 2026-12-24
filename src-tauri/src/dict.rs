pub mod mdict;

use std::sync::Arc;

use mdict::DictManager;

/// Shared, thread-safe dictionary manager shared across Tauri async commands
/// and the local resource HTTP server without single-thread serialization.
pub struct DictState(pub Arc<DictManager>);
