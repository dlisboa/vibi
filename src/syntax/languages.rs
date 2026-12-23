//! The grammars and their highlight queries, by LSP language id.
//!
//! Each grammar is behind a cargo feature `lang-<name>` (ADR 0009). The
//! queries come from the grammar crates. TypeScript and TSX build on the
//! JavaScript query, as the grammars' own docs say.

use std::sync::{LazyLock, OnceLock};

use tree_sitter::{Language, Query};

/// One language: its grammar and its highlight query, compiled on first
/// use.
pub struct LanguageConfig {
    /// The LSP language ids that use this grammar.
    pub ids: &'static [&'static str],
    /// The grammar.
    pub language: Language,
    parts: Vec<&'static str>,
    query: OnceLock<Option<Query>>,
    objects: OnceLock<Option<Query>>,
    indents: OnceLock<Option<Query>>,
    inline: OnceLock<Option<Query>>,
}

impl std::fmt::Debug for LanguageConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageConfig")
            .field("ids", &self.ids)
            .finish_non_exhaustive()
    }
}

impl LanguageConfig {
    /// The highlight query. Compiling one takes milliseconds, so each
    /// language compiles its own on first use. `None` if it does not
    /// compile.
    pub fn query(&self) -> Option<&Query> {
        self.query
            .get_or_init(|| Query::new(&self.language, &self.parts.concat()).ok())
            .as_ref()
    }

    /// The text object query (`queries/<lang>.scm`), compiled on first
    /// use. `None` for a language without one.
    pub fn objects(&self) -> Option<&Query> {
        let init = || Query::new(&self.language, objects_source(self.ids[0])?).ok();
        self.objects.get_or_init(init).as_ref()
    }

    /// The indent query (`queries/indent/<lang>.scm`, see
    /// `syntax::indent`), compiled on first use. `None` for a language
    /// without one.
    pub fn indents(&self) -> Option<&Query> {
        let init = || {
            let source = indent_source(self.ids[0])?.concat();
            Query::new(&self.language, &source).ok()
        };
        self.indents.get_or_init(init).as_ref()
    }

    /// The inline grammar of a language that has two layers. Only Markdown
    /// has one: its block grammar leaves the text of each paragraph to the
    /// inline grammar.
    #[cfg(feature = "lang-markdown")]
    pub fn inline_language(&self) -> Option<Language> {
        (self.ids[0] == "markdown").then(|| tree_sitter_md::INLINE_LANGUAGE.into())
    }

    /// The inline grammar of a language that has two layers.
    #[cfg(not(feature = "lang-markdown"))]
    pub fn inline_language(&self) -> Option<Language> {
        None
    }

    /// The highlight query of the inline grammar, compiled on first use.
    /// `None` for a language with one layer.
    pub fn inline_query(&self) -> Option<&Query> {
        let init = || {
            let language = self.inline_language()?;
            Query::new(&language, inline_source(self.ids[0])?).ok()
        };
        self.inline.get_or_init(init).as_ref()
    }
}

/// The source of one entry: ids, grammar and the query parts to join.
type Source = (&'static [&'static str], Language, Vec<&'static str>);

/// All built-in grammars. Only the grammar tables load here; the queries
/// compile on first use.
static LANGUAGES: LazyLock<Vec<LanguageConfig>> = LazyLock::new(|| {
    let config = |(ids, language, parts): Source| LanguageConfig {
        ids,
        language,
        parts,
        query: OnceLock::new(),
        objects: OnceLock::new(),
        indents: OnceLock::new(),
        inline: OnceLock::new(),
    };
    sources().into_iter().map(config).collect()
});

/// The grammar for the LSP language id `id`.
pub fn for_id(id: &str) -> Option<&'static LanguageConfig> {
    LANGUAGES.iter().find(|l| l.ids.contains(&id))
}

/// The LSP language ids of all built-in grammars.
pub fn ids() -> impl Iterator<Item = &'static str> {
    LANGUAGES.iter().flat_map(|l| l.ids.iter().copied())
}

#[allow(
    clippy::vec_init_then_push,
    unused_mut,
    reason = "each push is behind a feature"
)]
fn sources() -> Vec<Source> {
    let mut out: Vec<Source> = Vec::new();
    #[cfg(feature = "lang-rust")]
    out.push((
        &["rust"],
        tree_sitter_rust::LANGUAGE.into(),
        vec![tree_sitter_rust::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-toml")]
    out.push((
        &["toml"],
        tree_sitter_toml_ng::LANGUAGE.into(),
        vec![tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-markdown")]
    out.push((
        &["markdown"],
        tree_sitter_md::LANGUAGE.into(),
        vec![tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
    ));
    #[cfg(feature = "lang-json")]
    out.push((
        &["json"],
        tree_sitter_json::LANGUAGE.into(),
        vec![tree_sitter_json::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-python")]
    out.push((
        &["python"],
        tree_sitter_python::LANGUAGE.into(),
        vec![tree_sitter_python::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-javascript")]
    out.push(javascript());
    #[cfg(feature = "lang-typescript")]
    out.extend(typescript());
    #[cfg(feature = "lang-go")]
    out.push((
        &["go"],
        tree_sitter_go::LANGUAGE.into(),
        vec![tree_sitter_go::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-bash")]
    out.push((
        &["shellscript"],
        tree_sitter_bash::LANGUAGE.into(),
        vec![tree_sitter_bash::HIGHLIGHT_QUERY],
    ));
    #[cfg(feature = "lang-c")]
    out.push((
        &["c"],
        tree_sitter_c::LANGUAGE.into(),
        vec![tree_sitter_c::HIGHLIGHT_QUERY],
    ));
    #[cfg(feature = "lang-lua")]
    out.push((
        &["lua"],
        tree_sitter_lua::LANGUAGE.into(),
        vec![tree_sitter_lua::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-html")]
    out.push((
        &["html"],
        tree_sitter_html::LANGUAGE.into(),
        vec![tree_sitter_html::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-css")]
    out.push((
        &["css"],
        tree_sitter_css::LANGUAGE.into(),
        vec![tree_sitter_css::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-yaml")]
    out.push((
        &["yaml"],
        tree_sitter_yaml::LANGUAGE.into(),
        vec![tree_sitter_yaml::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-fish")]
    out.push((
        &["fish"],
        tree_sitter_fish::language(),
        vec![tree_sitter_fish::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-dockerfile")]
    out.push((
        &["dockerfile"],
        tree_sitter_containerfile::LANGUAGE.into(),
        vec![tree_sitter_containerfile::HIGHLIGHTS_QUERY],
    ));
    #[cfg(feature = "lang-ruby")]
    out.push((
        &["ruby"],
        tree_sitter_ruby::LANGUAGE.into(),
        vec![ruby_query()],
    ));
    out
}

#[cfg(feature = "lang-javascript")]
fn javascript() -> Source {
    let parts = vec![
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
    ];
    (
        &["javascript", "javascriptreact"],
        tree_sitter_javascript::LANGUAGE.into(),
        parts,
    )
}

/// TypeScript and TSX: the TypeScript query first, so that its patterns
/// win, then the JavaScript query.
#[cfg(feature = "lang-typescript")]
fn typescript() -> [Source; 2] {
    let ts = tree_sitter_typescript::HIGHLIGHTS_QUERY;
    #[cfg(feature = "lang-javascript")]
    let (js, jsx) = (
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
    );
    #[cfg(not(feature = "lang-javascript"))]
    let (js, jsx) = ("", "");
    [
        (
            &["typescript"],
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            vec![ts, js],
        ),
        (
            &["typescriptreact"],
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            vec![ts, js, jsx],
        ),
    ]
}

/// The highlight query of the inline grammar of the language `id`.
fn inline_source(id: &str) -> Option<&'static str> {
    match id {
        #[cfg(feature = "lang-markdown")]
        "markdown" => Some(tree_sitter_md::HIGHLIGHT_QUERY_INLINE),
        _ => None,
    }
}

/// The Ruby query without its two catch-all patterns. The first marks
/// every identifier as a `variable`, which hides the method names, because
/// the first pattern wins. The second marks every identifier as a method
/// unless `#is-not? local` holds. That predicate needs a locals query, and
/// vibi has none, so every variable would look like a method.
#[cfg(feature = "lang-ruby")]
fn ruby_query() -> &'static str {
    const CATCH_ALL: &str =
        "(identifier) @variable\n\n((identifier) @function.method\n (#is-not? local))\n";
    let query = tree_sitter_ruby::HIGHLIGHTS_QUERY;
    query.strip_prefix(CATCH_ALL).unwrap_or(query)
}

/// The parts of the indent query of the grammar whose first id is `id`.
/// JavaScript and TypeScript share a part, and so do JavaScript and TSX.
pub fn indent_source(id: &str) -> Option<Vec<&'static str>> {
    const JS: &str = include_str!("queries/indent/javascript.scm");
    const JSX: &str = include_str!("queries/indent/jsx.scm");
    const TS: &str = include_str!("queries/indent/typescript.scm");
    Some(match id {
        "rust" => vec![include_str!("queries/indent/rust.scm")],
        "javascript" => vec![JS, JSX],
        "typescript" => vec![JS, TS],
        "typescriptreact" => vec![JS, TS, JSX],
        "go" => vec![include_str!("queries/indent/go.scm")],
        "c" => vec![include_str!("queries/indent/c.scm")],
        "lua" => vec![include_str!("queries/indent/lua.scm")],
        "ruby" => vec![include_str!("queries/indent/ruby.scm")],
        "shellscript" => vec![include_str!("queries/indent/bash.scm")],
        "fish" => vec![include_str!("queries/indent/fish.scm")],
        "html" => vec![include_str!("queries/indent/html.scm")],
        _ => return None,
    })
}

/// The text object query of the grammar whose first id is `id`.
fn objects_source(id: &str) -> Option<&'static str> {
    Some(match id {
        "rust" => include_str!("queries/rust.scm"),
        "python" => include_str!("queries/python.scm"),
        "javascript" | "typescript" | "typescriptreact" => include_str!("queries/javascript.scm"),
        "go" => include_str!("queries/go.scm"),
        "c" => include_str!("queries/c.scm"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_indent_query_compiles() {
        for config in LANGUAGES.iter() {
            let Some(parts) = indent_source(config.ids[0]) else {
                continue;
            };
            if let Err(e) = Query::new(&config.language, &parts.concat()) {
                panic!("{}: {e}", config.ids[0]);
            }
        }
    }
}
