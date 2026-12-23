//! User rules that map a file name suffix to a language id (ADR 0014).
//!
//! A rule is a plain suffix, not a glob, so no new crate is necessary.
//! `config` does not import `editor`: a rule keeps the id as text, and
//! `editor::language::detect` skips a rule whose id it does not know.

/// The user rules, `(suffix, language id)`, in the order of `add`.
#[derive(Debug, Clone, Default)]
pub struct Filetypes {
    rules: Vec<(&'static str, &'static str)>,
}

impl Filetypes {
    /// Give the language `id` to each file name that ends with `suffix`.
    /// Example: `add(".yaml.tpl", "yaml")`.
    pub fn add(&mut self, suffix: &'static str, id: &'static str) {
        self.rules.push((suffix, id));
    }

    /// The id of the longest suffix that `file_name` ends with. The match
    /// is case-sensitive. A suffix equal to the full name matches. If two
    /// rules have the same suffix, the last one added wins.
    pub fn find(&self, file_name: &str) -> Option<&'static str> {
        self.rules
            .iter()
            .filter(|(suffix, _)| file_name.ends_with(suffix))
            .max_by_key(|(suffix, _)| suffix.len())
            .map(|&(_, id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(pairs: &[(&'static str, &'static str)]) -> Filetypes {
        let mut rules = Filetypes::default();
        for (suffix, id) in pairs {
            rules.add(suffix, id);
        }
        rules
    }

    #[test]
    fn longest_suffix_wins() {
        let rules = rules(&[(".tpl", "json"), (".yaml.tpl", "yaml")]);
        assert_eq!(rules.find(".yaml.tpl"), Some("yaml"));
        assert_eq!(rules.find("deploy.yaml.tpl"), Some("yaml"));
        assert_eq!(rules.find("a.tpl"), Some("json"));
        assert_eq!(rules.find("a.rs"), None);
    }

    #[test]
    fn suffix_equal_to_the_name_matches() {
        let rules = rules(&[(".jsonl", "json")]);
        assert_eq!(rules.find(".jsonl"), Some("json"));
        assert_eq!(rules.find("log.jsonl"), Some("json"));
    }

    #[test]
    fn match_is_case_sensitive() {
        let rules = rules(&[(".jsonl", "json")]);
        assert_eq!(rules.find("LOG.JSONL"), None);
    }

    #[test]
    fn no_rules_find_nothing() {
        assert_eq!(Filetypes::default().find("a.rs"), None);
    }
}
