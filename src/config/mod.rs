//! Configuration as Rust code (ADR 0004).
//!
//! `Config::default()` holds the defaults. `Config::load()` takes the
//! defaults and then runs `user_config::user_config`, which you edit to
//! change them. Rebuild vibi after an edit. See `docs/configuration.md`.
//!
//! Tests use `Config::default()`, so a change in `user_config.rs` does not
//! change test results.

pub mod filetypes;
pub mod formatter;
pub mod lsp;
pub mod options;
pub mod themes;
pub mod user_config;

use crate::input::default_keys::default_keymaps;
use crate::input::keymap::Keymaps;
use crate::ui::theme::Theme;
use options::Options;

/// All configuration.
#[derive(Debug, Clone)]
pub struct Config {
    /// Editor options.
    pub options: Options,
    /// Colors for each part of the UI.
    pub theme: Theme,
    /// Key bindings for each mode.
    pub keys: Keymaps,
    /// The language servers.
    pub lsp: lsp::LspConfig,
    /// External CLI formatters, in order of preference.
    pub formatters: Vec<formatter::FormatterSpec>,
    /// User rules: a file name suffix gives a language id.
    pub filetypes: filetypes::Filetypes,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            options: Options::default(),
            theme: themes::dark(),
            keys: default_keymaps(),
            lsp: lsp::LspConfig::defaults(),
            formatters: Vec::new(),
            filetypes: filetypes::Filetypes::default(),
        }
    }
}

impl Config {
    /// The defaults, changed by `user_config.rs`. The binary uses this.
    pub fn load() -> Config {
        let mut config = Config::default();
        user_config::user_config(&mut config);
        crate::startup::mark("config: user_config applied");
        config
    }
}
