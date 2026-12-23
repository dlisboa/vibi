//! Your configuration. Edit this file, then rebuild vibi:
//!
//! ```sh
//! cargo install --path .
//! ```
//!
//! `user_config` gets the defaults and changes them. A wrong field name or
//! a wrong type is a compile error. See `docs/configuration.md`.

use super::Config;

/// Change the default configuration. Examples:
///
/// ```ignore
/// cfg.options.tab_width = 2;
/// cfg.options.scrolloff = 8;
/// cfg.options.cursorline = false;
/// cfg.filetypes.add(".yaml.tpl", "yaml");
/// ```
pub fn user_config(cfg: &mut Config) {
    let _ = cfg;
}
