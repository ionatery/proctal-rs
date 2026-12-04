//! Proctal core: session engine, providers, transcript, prompt, stores, importers.
//! Pure Rust, no Tauri. Compiles and tests on Linux.

pub mod contracts;
pub mod endpoint;
pub mod net;
pub mod providers;
pub mod redact;
pub mod sse;

pub use contracts::*;
pub use redact::Redacted;
