//! The grammars and their highlight queries, by LSP language id.
//!
//! Lookup order for an id (ADR 0015):
//! 1. The in-memory cache of loaded languages.
//! 2. A grammar compiled into the binary (`lang-*` feature).
//! 3. A runtime pack in [`super::loader::grammars_dir`].
//!
//! Each language loads and compiles its query on first use. Negative lookups
//! are not cached so a grammar installed with `:grammar install` works at
//! once in the same session.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, OnceLock, PoisonError, RwLock};

use tree_sitter::{Language, Query};

use super::loader::{self, LoadError, LoadedPack};
use super::registry;

/// One language: its grammar and its highlight query, compiled on first
/// use.
pub struct LanguageConfig {
    /// The LSP language ids that use this grammar.
    pub ids: &'static [&'static str],
    /// The grammar.
    pub language: Language,
    highlights: String,
    query: OnceLock<Option<Query>>,
    objects_override: Option<String>,
    objects: OnceLock<Option<Query>>,
    inline_language: Option<Language>,
    inline_highlights: Option<String>,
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
    /// Build a configuration from its loaded parts.
    fn from_parts(
        ids: &'static [&'static str],
        language: Language,
        highlights: String,
        inline: Option<(Language, String)>,
        objects_override: Option<String>,
    ) -> Self {
        let (inline_language, inline_highlights) = match inline {
            Some((lang, src)) => (Some(lang), Some(src)),
            None => (None, None),
        };
        Self {
            ids,
            language,
            highlights,
            query: OnceLock::new(),
            objects_override,
            objects: OnceLock::new(),
            inline_language,
            inline_highlights,
            inline: OnceLock::new(),
        }
    }

    /// Build a configuration from a dynamically loaded pack.
    fn from_pack(ids: &'static [&'static str], pack: LoadedPack) -> Self {
        Self::from_parts(
            ids,
            pack.language,
            pack.highlights,
            pack.inline,
            pack.objects,
        )
    }

    /// True if the highlight query has already been compiled.
    pub fn has_compiled_query(&self) -> bool {
        self.query.get().is_some()
    }

    /// The highlight query. Each language compiles its own on first use.
    /// `None` if it does not compile.
    pub fn query(&self) -> Option<&Query> {
        self.query
            .get_or_init(|| Query::new(&self.language, &self.highlights).ok())
            .as_ref()
    }

    /// The text object query (`<pack>/textobjects.scm` or built-in
    /// `queries/<lang>.scm`), compiled on first use.
    pub fn objects(&self) -> Option<&Query> {
        let init = || {
            let src = self
                .objects_override
                .as_deref()
                .or_else(|| objects_source(self.ids[0]))?;
            Query::new(&self.language, src).ok()
        };
        self.objects.get_or_init(init).as_ref()
    }

    /// The inline grammar of a language that has two layers (Markdown).
    pub fn inline_language(&self) -> Option<Language> {
        self.inline_language.clone()
    }

    /// The highlight query of the inline grammar, compiled on first use.
    /// `None` for a language with one layer.
    pub fn inline_query(&self) -> Option<&Query> {
        let init = || {
            let language = self.inline_language.as_ref()?;
            let source = self.inline_highlights.as_deref()?;
            Query::new(language, source).ok()
        };
        self.inline.get_or_init(init).as_ref()
    }
}

/// Why [`for_id_result`] could not return a grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LookupError {
    /// The language is not in the catalog and has no custom pack on disk.
    Unknown,
    /// A known catalog language whose pack is not installed yet.
    NotInstalled(&'static str),
    /// A pack exists on disk but failed to load (ABI mismatch, corrupt
    /// library, missing query).
    Load(LoadError),
}

/// Loaded languages cached by LSP language id. Entries are leaked to
/// `'static` because loaded dylibs stay resident for the life of the process.
static CACHE: LazyLock<RwLock<HashMap<String, &'static LanguageConfig>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// The grammar for the LSP language id `id`, if available (built in or
/// installed as a runtime pack).
pub fn for_id(id: &str) -> Option<&'static LanguageConfig> {
    for_id_result(id).ok()
}

/// Look up the grammar for `id`, distinguishing an unknown language from a
/// missing or broken pack.
///
/// # Errors
///
/// Returns [`LookupError`] when no built-in grammar or valid runtime pack
/// is available for `id`.
pub fn for_id_result(id: &str) -> Result<&'static LanguageConfig, LookupError> {
    if let Some(&cfg) = CACHE.read().unwrap_or_else(PoisonError::into_inner).get(id) {
        return Ok(cfg);
    }
    let config = load_uncached(id)?;
    let leaked: &'static LanguageConfig = Box::leak(Box::new(config));
    let mut cache = CACHE.write().unwrap_or_else(PoisonError::into_inner);
    for &lang_id in leaked.ids {
        cache.insert(lang_id.to_string(), leaked);
    }
    Ok(leaked)
}

/// Remove a pack (by pack name or LSP language id) from the in-memory
/// cache. Used after `:grammar remove` or `:grammar install` to reload.
pub fn evict(name_or_id: &str) {
    let mut cache = CACHE.write().unwrap_or_else(PoisonError::into_inner);
    if let Some(spec) = registry::find(name_or_id) {
        for &id in spec.ids {
            cache.remove(id);
        }
    } else {
        cache.remove(name_or_id);
    }
}

/// Load a runtime grammar pack for `id` directly from `dir`, without
/// touching the global cache or built-in static features. Used by tests.
///
/// # Errors
///
/// Returns [`LoadError`] if `dir` does not contain a valid pack for `id`.
pub fn load_from_dir(dir: &Path, id: &str) -> Result<LanguageConfig, LoadError> {
    if let Some(spec) = registry::find(id) {
        let pack = loader::load_pack(dir, spec.name, spec.symbol, spec.inline.map(|i| i.symbol))?;
        return Ok(LanguageConfig::from_pack(spec.ids, pack));
    }
    let symbol = format!("tree_sitter_{}", id.replace('-', "_"));
    let pack = loader::load_pack(dir, id, &symbol, None)?;
    let leaked_id: &'static str = Box::leak(id.to_string().into_boxed_str());
    let ids: &'static [&'static str] = Box::leak(vec![leaked_id].into_boxed_slice());
    Ok(LanguageConfig::from_pack(ids, pack))
}

/// Load a single language without reading `CACHE`: static feature first,
/// then runtime pack from [`loader::grammars_dir`].
fn load_uncached(id: &str) -> Result<LanguageConfig, LookupError> {
    if let Some(config) = builtin_for_id(id) {
        return Ok(config);
    }
    let dir = loader::grammars_dir();
    if let Some(spec) = registry::find(id) {
        let Some(dir) = dir else {
            return Err(LookupError::NotInstalled(spec.name));
        };
        return match loader::load_pack(&dir, spec.name, spec.symbol, spec.inline.map(|i| i.symbol))
        {
            Ok(pack) => Ok(LanguageConfig::from_pack(spec.ids, pack)),
            Err(LoadError::NotInstalled { .. }) => Err(LookupError::NotInstalled(spec.name)),
            Err(e) => Err(LookupError::Load(e)),
        };
    }
    load_custom_pack(dir.as_deref(), id)
}

/// Allow users to drop arbitrary `<id>/parser.dylib` packs in the grammars
/// directory for languages outside the built-in catalog (for example `cpp`).
fn load_custom_pack(dir: Option<&Path>, id: &str) -> Result<LanguageConfig, LookupError> {
    let Some(dir) = dir else {
        return Err(LookupError::Unknown);
    };
    if !is_safe_pack_name(id) {
        return Err(LookupError::Unknown);
    }
    match load_from_dir(dir, id) {
        Ok(cfg) => Ok(cfg),
        Err(LoadError::NotInstalled { .. }) => Err(LookupError::Unknown),
        Err(e) => Err(LookupError::Load(e)),
    }
}

/// True if `id` is a single safe directory component.
fn is_safe_pack_name(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Build a static `LanguageConfig` for `id` if its `lang-*` feature is on.
#[allow(
    clippy::too_many_lines,
    reason = "flat dispatch table over optional lang-* features"
)]
fn builtin_for_id(id: &str) -> Option<LanguageConfig> {
    match id {
        #[cfg(feature = "lang-rust")]
        "rust" => Some(static_one(
            &["rust"],
            tree_sitter_rust::LANGUAGE.into(),
            &[tree_sitter_rust::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-toml")]
        "toml" => Some(static_one(
            &["toml"],
            tree_sitter_toml_ng::LANGUAGE.into(),
            &[tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-markdown")]
        "markdown" => Some(LanguageConfig::from_parts(
            &["markdown"],
            tree_sitter_md::LANGUAGE.into(),
            tree_sitter_md::HIGHLIGHT_QUERY_BLOCK.to_string(),
            Some((
                tree_sitter_md::INLINE_LANGUAGE.into(),
                tree_sitter_md::HIGHLIGHT_QUERY_INLINE.to_string(),
            )),
            None,
        )),
        #[cfg(feature = "lang-json")]
        "json" => Some(static_one(
            &["json"],
            tree_sitter_json::LANGUAGE.into(),
            &[tree_sitter_json::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-python")]
        "python" => Some(static_one(
            &["python"],
            tree_sitter_python::LANGUAGE.into(),
            &[tree_sitter_python::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-javascript")]
        "javascript" | "javascriptreact" => Some(static_one(
            &["javascript", "javascriptreact"],
            tree_sitter_javascript::LANGUAGE.into(),
            &[
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            ],
        )),
        #[cfg(feature = "lang-typescript")]
        "typescript" => Some(static_typescript(false)),
        #[cfg(feature = "lang-typescript")]
        "typescriptreact" => Some(static_typescript(true)),
        #[cfg(feature = "lang-go")]
        "go" => Some(static_one(
            &["go"],
            tree_sitter_go::LANGUAGE.into(),
            &[tree_sitter_go::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-bash")]
        "shellscript" => Some(static_one(
            &["shellscript"],
            tree_sitter_bash::LANGUAGE.into(),
            &[tree_sitter_bash::HIGHLIGHT_QUERY],
        )),
        #[cfg(feature = "lang-c")]
        "c" => Some(static_one(
            &["c"],
            tree_sitter_c::LANGUAGE.into(),
            &[tree_sitter_c::HIGHLIGHT_QUERY],
        )),
        #[cfg(feature = "lang-lua")]
        "lua" => Some(static_one(
            &["lua"],
            tree_sitter_lua::LANGUAGE.into(),
            &[tree_sitter_lua::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-html")]
        "html" => Some(static_one(
            &["html"],
            tree_sitter_html::LANGUAGE.into(),
            &[tree_sitter_html::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-css")]
        "css" => Some(static_one(
            &["css"],
            tree_sitter_css::LANGUAGE.into(),
            &[tree_sitter_css::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-yaml")]
        "yaml" => Some(static_one(
            &["yaml"],
            tree_sitter_yaml::LANGUAGE.into(),
            &[tree_sitter_yaml::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-fish")]
        "fish" => Some(static_one(
            &["fish"],
            tree_sitter_fish::language(),
            &[tree_sitter_fish::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-dockerfile")]
        "dockerfile" => Some(static_one(
            &["dockerfile"],
            tree_sitter_containerfile::LANGUAGE.into(),
            &[tree_sitter_containerfile::HIGHLIGHTS_QUERY],
        )),
        #[cfg(feature = "lang-ruby")]
        "ruby" => Some(static_one(
            &["ruby"],
            tree_sitter_ruby::LANGUAGE.into(),
            &[strip_ruby_catch_all(tree_sitter_ruby::HIGHLIGHTS_QUERY)],
        )),
        _ => None,
    }
}

#[allow(dead_code, reason = "used only when at least one lang-* feature is on")]
fn static_one(ids: &'static [&'static str], language: Language, parts: &[&str]) -> LanguageConfig {
    LanguageConfig::from_parts(ids, language, parts.concat(), None, None)
}

/// TypeScript and TSX: the TypeScript query first, so that its patterns
/// win, then the JavaScript query.
#[cfg(feature = "lang-typescript")]
fn static_typescript(tsx: bool) -> LanguageConfig {
    let ts = tree_sitter_typescript::HIGHLIGHTS_QUERY;
    #[cfg(feature = "lang-javascript")]
    let (js, jsx) = (
        tree_sitter_javascript::HIGHLIGHT_QUERY,
        tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
    );
    #[cfg(not(feature = "lang-javascript"))]
    let (js, jsx) = ("", "");
    if tsx {
        static_one(
            &["typescriptreact"],
            tree_sitter_typescript::LANGUAGE_TSX.into(),
            &[ts, js, jsx],
        )
    } else {
        static_one(
            &["typescript"],
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            &[ts, js],
        )
    }
}

/// Strip Ruby's two catch-all identifier patterns. The first marks every
/// identifier as `variable`, hiding method names because the first pattern
/// wins. The second marks every identifier as a method unless
/// `#is-not? local` holds, which needs a locals query that vibi does not
/// load.
pub fn strip_ruby_catch_all(query: &str) -> &str {
    const CATCH_ALL: &str =
        "(identifier) @variable\n\n((identifier) @function.method\n (#is-not? local))\n";
    query.strip_prefix(CATCH_ALL).unwrap_or(query)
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
