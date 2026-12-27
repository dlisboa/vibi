//! External CLI formatters. `user_config.rs` can configure one or more
//! `FormatterSpec` values per language.
//!
//! Each formatter reads buffer text from stdin and writes formatted text to
//! stdout. When a language has both an external formatter and a language
//! server, the external formatter runs instead of the server.

/// How to run one external CLI formatter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatterSpec {
    /// The LSP `languageId`s that this formatter handles (for example `"rust"`).
    pub languages: Vec<&'static str>,
    /// The program and its arguments. Arguments may use `{filepath}`,
    /// `{filedir}` and `{filename}` placeholders.
    pub command: Vec<String>,
    /// Override `Options::auto_format` for these languages. `None` follows
    /// the global `auto_format` option.
    pub auto_format: Option<bool>,
}

impl FormatterSpec {
    /// A formatter spec for `languages` running `command`, following the
    /// global `auto_format` option.
    pub fn new(languages: &[&'static str], command: &[&str]) -> Self {
        Self {
            languages: languages.to_vec(),
            command: command.iter().map(|s| (*s).to_string()).collect(),
            auto_format: None,
        }
    }

    /// Override `Options::auto_format` for the languages of this spec.
    #[must_use]
    pub fn with_auto_format(mut self, auto_format: bool) -> Self {
        self.auto_format = Some(auto_format);
        self
    }

    /// The program name, for lookup, messages and `--health`.
    pub fn program(&self) -> &str {
        self.command.first().map_or("", String::as_str)
    }

    /// True if this formatter applies to `language` (an LSP `languageId`).
    pub fn handles(&self, language: &str) -> bool {
        self.languages.contains(&language)
    }

    /// Whether format-on-save is active for this formatter, given the
    /// global `Options::auto_format` setting.
    pub fn should_auto_format(&self, global: bool) -> bool {
        self.auto_format.unwrap_or(global)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_helpers() {
        let spec = FormatterSpec::new(&["rust"], &["rustfmt", "--edition", "2024"]);
        assert_eq!(spec.program(), "rustfmt");
        assert!(spec.handles("rust"));
        assert!(!spec.handles("python"));
        assert!(!spec.should_auto_format(false));
        assert!(spec.should_auto_format(true));

        let forced = spec.clone().with_auto_format(true);
        assert!(forced.should_auto_format(false));
        let disabled = spec.with_auto_format(false);
        assert!(!disabled.should_auto_format(true));
    }
}
