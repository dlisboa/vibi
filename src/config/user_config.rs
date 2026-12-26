//! Your configuration. Edit this file, then rebuild vibi:
//!
//! ```sh
//! cargo install --path .
//! ```
//!
//! `user_config` gets the defaults and changes them. A wrong field name or
//! a wrong type is a compile error. See `docs/configuration.md`.

use super::Config;
use crate::config::formatter::FormatterSpec;

/// Change the default configuration. Examples:
///
/// ```ignore
/// use crate::config::formatter::FormatterSpec;
///
/// cfg.options.tab_width = 2;
/// cfg.options.scrolloff = 8;
/// cfg.options.cursorline = false;
/// cfg.options.auto_format = true;
/// cfg.formatters.push(FormatterSpec::new(&["rust"], &["rustfmt", "--edition", "2024"]));
/// cfg.filetypes.add(".yaml.tpl", "yaml");
/// ```
pub fn user_config(cfg: &mut Config) {
    cfg.options.auto_format = true;
    cfg.formatters.push(FormatterSpec::new(
        &["rust"],
        &["rustfmt", "--edition", "2024"],
    ));
    cfg.formatters
        .push(FormatterSpec::new(&["go"], &["gofumpt"]));
}
