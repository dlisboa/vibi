//! vibi: a terminal editor that moves like vi and feels like Helix.
//!
//! The crate is a library plus the `vibi` binary (`src/main.rs`). The
//! binary is a thin shell. All behavior is in this library, so tests and
//! the headless harness can drive the same code as the real terminal.
//!
//! Read `docs/README.md` for the reading order and `docs/architecture.md`
//! for the layers. The dependency rule: `core` imports nothing from the
//! project, and every other layer imports only the layers below it.

/// The version string, taken from `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod app;
pub mod clock;
pub mod commands;
pub mod config;
pub mod core;
pub mod editor;
pub mod event;
pub mod fuzzy;
pub mod help;
pub mod input;
pub mod job;
pub mod lsp;
pub mod program;
pub mod startup;
pub mod syntax;
pub mod term;
pub mod testing;
pub mod ui;
