//! The grammars and their queries, by LSP language id.
//!
//! Each grammar is behind a cargo feature `lang-<name>` (ADR 0009), and
//! `LANGUAGES` has one entry for it. The highlight queries come from the
//! grammar crates. TypeScript and TSX build on the JavaScript queries, as
//! the grammars' own docs say.

use std::sync::{LazyLock, OnceLock};

use tree_sitter::{Language, Query};

#[cfg(feature = "lang-javascript")]
use tree_sitter_javascript as js;

/// The queries that TypeScript takes from JavaScript, in a build without
/// the JavaScript grammar.
#[cfg(all(feature = "lang-typescript", not(feature = "lang-javascript")))]
mod js {
    pub const HIGHLIGHT_QUERY: &str = "";
    pub const JSX_HIGHLIGHT_QUERY: &str = "";
    pub const INJECTIONS_QUERY: &str = "";
}

/// One language: its grammar and its queries.
pub struct LanguageConfig {
    /// The LSP language ids that use this grammar. The first one names it.
    ids: &'static [&'static str],
    /// The grammar.
    pub language: Language,
    highlights: LazyQuery,
    objects: LazyQuery,
    indents: LazyQuery,
    injections: LazyQuery,
}

impl std::fmt::Debug for LanguageConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LanguageConfig")
            .field("ids", &self.ids)
            .finish_non_exhaustive()
    }
}

impl LanguageConfig {
    /// The id that names the grammar.
    pub fn id(&self) -> &'static str {
        self.ids[0]
    }

    /// The highlight query. `None` if it does not compile.
    pub fn query(&self) -> Option<&Query> {
        self.highlights.get(&self.language)
    }

    /// The text object query (`queries/<lang>.scm`). `None` for a language
    /// without one.
    pub fn objects(&self) -> Option<&Query> {
        self.objects.get(&self.language)
    }

    /// The indent query (`queries/indent/<lang>.scm`, see
    /// `syntax::indent`). `None` for a language without one.
    pub fn indents(&self) -> Option<&Query> {
        self.indents.get(&self.language)
    }

    /// The injections query. It finds the parts of the text that are in
    /// another language (`syntax::injections`). `None` for a language
    /// without one. The queries come from the grammar crates, but the Go
    /// one is vibi's own. Rust and Lua ship one too, but it makes a layer
    /// of each macro body for little gain.
    pub fn injections(&self) -> Option<&Query> {
        self.injections.get(&self.language)
    }
}

/// A query that compiles on its first use, because that takes milliseconds.
#[derive(Default)]
struct LazyQuery {
    /// The parts of the source, to join. An empty source is no query.
    parts: Vec<&'static str>,
    compiled: OnceLock<Option<Query>>,
}

impl LazyQuery {
    /// The query for the grammar `language`. `None` if there is none, or if
    /// it does not compile.
    fn get(&self, language: &Language) -> Option<&Query> {
        let compile = || {
            let source = self.parts.concat();
            if source.is_empty() {
                return None;
            }
            Query::new(language, &source).ok()
        };
        self.compiled.get_or_init(compile).as_ref()
    }
}

/// The query that joins `parts`.
#[allow(dead_code, reason = "a build without grammars has no entries")]
fn query(parts: &[&'static str]) -> LazyQuery {
    LazyQuery {
        parts: parts.to_vec(),
        ..LazyQuery::default()
    }
}

/// A language with a highlight query and no other queries.
#[allow(dead_code, reason = "a build without grammars has no entries")]
fn grammar(
    ids: &'static [&'static str],
    language: impl Into<Language>,
    highlights: &[&'static str],
) -> LanguageConfig {
    LanguageConfig {
        ids,
        language: language.into(),
        highlights: query(highlights),
        objects: LazyQuery::default(),
        indents: LazyQuery::default(),
        injections: LazyQuery::default(),
    }
}

/// The id of the inline grammar of Markdown. It is a part of Markdown, not
/// a language that a buffer can have.
pub const MARKDOWN_INLINE: &str = "markdown_inline";

/// All built-in grammars. Only the grammar tables load here; the queries
/// compile on first use.
static LANGUAGES: LazyLock<Vec<LanguageConfig>> = LazyLock::new(|| {
    Vec::from([
        #[cfg(feature = "lang-rust")]
        LanguageConfig {
            objects: query(&[include_str!("queries/rust.scm")]),
            indents: query(&[include_str!("queries/indent/rust.scm")]),
            ..grammar(
                &["rust"],
                tree_sitter_rust::LANGUAGE,
                &[tree_sitter_rust::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-toml")]
        grammar(
            &["toml"],
            tree_sitter_toml_ng::LANGUAGE,
            &[tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
        ),
        // Markdown is two grammars: blocks, and the text inside them. The
        // block grammar injects the inline one.
        #[cfg(feature = "lang-markdown")]
        LanguageConfig {
            injections: query(&[tree_sitter_md::INJECTION_QUERY_BLOCK]),
            ..grammar(
                &["markdown"],
                tree_sitter_md::LANGUAGE,
                &[tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
            )
        },
        #[cfg(feature = "lang-markdown")]
        grammar(
            &[MARKDOWN_INLINE],
            tree_sitter_md::INLINE_LANGUAGE,
            &[tree_sitter_md::HIGHLIGHT_QUERY_INLINE],
        ),
        #[cfg(feature = "lang-json")]
        grammar(
            &["json"],
            tree_sitter_json::LANGUAGE,
            &[tree_sitter_json::HIGHLIGHTS_QUERY],
        ),
        #[cfg(feature = "lang-python")]
        LanguageConfig {
            objects: query(&[include_str!("queries/python.scm")]),
            ..grammar(
                &["python"],
                tree_sitter_python::LANGUAGE,
                &[tree_sitter_python::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-javascript")]
        LanguageConfig {
            objects: query(&[include_str!("queries/javascript.scm")]),
            indents: query(&[
                include_str!("queries/indent/javascript.scm"),
                include_str!("queries/indent/jsx.scm"),
            ]),
            injections: query(&[js::INJECTIONS_QUERY]),
            ..grammar(
                &["javascript", "javascriptreact"],
                js::LANGUAGE,
                &[js::HIGHLIGHT_QUERY, js::JSX_HIGHLIGHT_QUERY],
            )
        },
        // TypeScript and TSX: the TypeScript query first, so that its
        // patterns win, then the JavaScript query.
        #[cfg(feature = "lang-typescript")]
        LanguageConfig {
            objects: query(&[include_str!("queries/javascript.scm")]),
            indents: query(&[
                include_str!("queries/indent/javascript.scm"),
                include_str!("queries/indent/typescript.scm"),
            ]),
            injections: query(&[js::INJECTIONS_QUERY]),
            ..grammar(
                &["typescript"],
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
                &[
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    js::HIGHLIGHT_QUERY,
                ],
            )
        },
        #[cfg(feature = "lang-typescript")]
        LanguageConfig {
            objects: query(&[include_str!("queries/javascript.scm")]),
            indents: query(&[
                include_str!("queries/indent/javascript.scm"),
                include_str!("queries/indent/typescript.scm"),
                include_str!("queries/indent/jsx.scm"),
            ]),
            injections: query(&[js::INJECTIONS_QUERY]),
            ..grammar(
                &["typescriptreact"],
                tree_sitter_typescript::LANGUAGE_TSX,
                &[
                    tree_sitter_typescript::HIGHLIGHTS_QUERY,
                    js::HIGHLIGHT_QUERY,
                    js::JSX_HIGHLIGHT_QUERY,
                ],
            )
        },
        #[cfg(feature = "lang-go")]
        LanguageConfig {
            objects: query(&[include_str!("queries/go.scm")]),
            indents: query(&[include_str!("queries/indent/go.scm")]),
            injections: query(&[include_str!("queries/go.injections.scm")]),
            ..grammar(
                &["go"],
                tree_sitter_go::LANGUAGE,
                &[tree_sitter_go::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-bash")]
        LanguageConfig {
            indents: query(&[include_str!("queries/indent/bash.scm")]),
            ..grammar(
                &["shellscript"],
                tree_sitter_bash::LANGUAGE,
                &[tree_sitter_bash::HIGHLIGHT_QUERY],
            )
        },
        #[cfg(feature = "lang-c")]
        LanguageConfig {
            objects: query(&[include_str!("queries/c.scm")]),
            indents: query(&[include_str!("queries/indent/c.scm")]),
            ..grammar(
                &["c"],
                tree_sitter_c::LANGUAGE,
                &[tree_sitter_c::HIGHLIGHT_QUERY],
            )
        },
        #[cfg(feature = "lang-lua")]
        LanguageConfig {
            indents: query(&[include_str!("queries/indent/lua.scm")]),
            ..grammar(
                &["lua"],
                tree_sitter_lua::LANGUAGE,
                &[tree_sitter_lua::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-html")]
        LanguageConfig {
            indents: query(&[include_str!("queries/indent/html.scm")]),
            injections: query(&[tree_sitter_html::INJECTIONS_QUERY]),
            ..grammar(
                &["html"],
                tree_sitter_html::LANGUAGE,
                &[tree_sitter_html::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-css")]
        grammar(
            &["css"],
            tree_sitter_css::LANGUAGE,
            &[tree_sitter_css::HIGHLIGHTS_QUERY],
        ),
        #[cfg(feature = "lang-yaml")]
        grammar(
            &["yaml"],
            tree_sitter_yaml::LANGUAGE,
            &[tree_sitter_yaml::HIGHLIGHTS_QUERY],
        ),
        #[cfg(feature = "lang-sql")]
        grammar(
            &["sql"],
            tree_sitter_sqlite3::LANGUAGE,
            &[tree_sitter_sqlite3::HIGHLIGHTS_QUERY],
        ),
        #[cfg(feature = "lang-fish")]
        LanguageConfig {
            indents: query(&[include_str!("queries/indent/fish.scm")]),
            ..grammar(
                &["fish"],
                tree_sitter_fish::language(),
                &[tree_sitter_fish::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-dockerfile")]
        LanguageConfig {
            injections: query(&[tree_sitter_containerfile::INJECTIONS_QUERY]),
            ..grammar(
                &["dockerfile"],
                tree_sitter_containerfile::LANGUAGE,
                &[tree_sitter_containerfile::HIGHLIGHTS_QUERY],
            )
        },
        #[cfg(feature = "lang-ruby")]
        LanguageConfig {
            indents: query(&[include_str!("queries/indent/ruby.scm")]),
            ..grammar(&["ruby"], tree_sitter_ruby::LANGUAGE, &[ruby_query()])
        },
    ])
});

/// The grammar for the LSP language id `id`.
pub fn for_id(id: &str) -> Option<&'static LanguageConfig> {
    LANGUAGES.iter().find(|l| l.ids.contains(&id))
}

/// The LSP language ids of all built-in grammars.
pub fn ids() -> impl Iterator<Item = &'static str> {
    (LANGUAGES.iter().flat_map(|l| l.ids.iter().copied())).filter(|&id| id != MARKDOWN_INLINE)
}

/// The language id for a short name: a fence info string, a file type
/// alias. Other names come back as they are.
pub fn canonical_name(name: &str) -> &str {
    match name {
        "rs" => "rust",
        "py" => "python",
        "js" => "javascript",
        "ts" => "typescript",
        "tsx" => "typescriptreact",
        "sh" | "bash" | "zsh" => "shellscript",
        "md" => "markdown",
        "yml" => "yaml",
        "sqlite" | "postgres" | "postgresql" | "mysql" => "sql",
        other => other,
    }
}

/// The grammar for the language that an injections query names.
pub fn for_injection(name: &str) -> Option<&'static LanguageConfig> {
    for_id(canonical_name(name))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_indent_query_compiles() {
        for config in LANGUAGES.iter() {
            let source = config.indents.parts.concat();
            if let Err(e) = Query::new(&config.language, &source) {
                panic!("{}: {e}", config.id());
            }
        }
    }
}
