//! The catalog of known tree-sitter grammar packs (ADR 0015).
//!
//! Each entry maps a pack name (the directory under the grammars folder) to
//! its LSP language ids, its C entry point, its pinned upstream repository
//! and commit, its Cargo crate prefix, and the query files that make its
//! `highlights.scm`.

use std::fmt::Write as _;
use std::path::Path;

use super::loader;

/// The inline sub-grammar of a two-layer language (Markdown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineSpec {
    /// C symbol exported by `inline.dylib`.
    pub symbol: &'static str,
    /// Subdirectory containing `src/parser.c`.
    pub subdir: &'static str,
    /// Path to the inline highlight query inside the repository.
    pub query: &'static str,
}

/// An extra highlight query pulled from another catalog entry (TypeScript
/// and TSX build on the JavaScript highlight queries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExtraQuery {
    /// Catalog pack name that provides the query file.
    pub pack: &'static str,
    /// Path to the query file inside that pack's repository.
    pub path: &'static str,
}

/// One grammar pack in the built-in catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrammarSpec {
    /// Pack folder name, e.g. `"rust"`, `"tsx"`, `"bash"`.
    pub name: &'static str,
    /// LSP language ids served by this grammar.
    pub ids: &'static [&'static str],
    /// C symbol exported by `parser.dylib`.
    pub symbol: &'static str,
    /// Subdirectory holding `src/parser.c` (empty for the repository root).
    pub subdir: &'static str,
    /// Query files inside this repository, concatenated in order.
    pub queries: &'static [&'static str],
    /// Additional query files appended from another catalog pack.
    pub extra_queries: &'static [ExtraQuery],
    /// Optional inline sub-grammar (Markdown).
    pub inline: Option<InlineSpec>,
    /// Upstream git repository URL.
    pub repo: &'static str,
    /// Pinned git commit SHA matching the verified Cargo crate version.
    pub rev: &'static str,
    /// Cargo crate name prefix for offline builds from Cargo's registry cache.
    pub crate_name: &'static str,
    /// Strip the two catch-all identifier patterns in Ruby's highlight query.
    pub strip_ruby_catch_all: bool,
}

/// All 18 grammar packs in the catalog.
pub const GRAMMARS: &[GrammarSpec] = &[
    GrammarSpec {
        name: "rust",
        ids: &["rust"],
        symbol: "tree_sitter_rust",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-rust",
        rev: "e2bee853694a1d3e0f6ef308fe3674542fec95d7",
        crate_name: "tree-sitter-rust",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "toml",
        ids: &["toml"],
        symbol: "tree_sitter_toml",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter-grammars/tree-sitter-toml",
        rev: "64b56832c2cffe41758f28e05c756a3a98d16f41",
        crate_name: "tree-sitter-toml-ng",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "markdown",
        ids: &["markdown"],
        symbol: "tree_sitter_markdown",
        subdir: "tree-sitter-markdown",
        queries: &["tree-sitter-markdown/queries/highlights.scm"],
        extra_queries: &[],
        inline: Some(InlineSpec {
            symbol: "tree_sitter_markdown_inline",
            subdir: "tree-sitter-markdown-inline",
            query: "tree-sitter-markdown-inline/queries/highlights.scm",
        }),
        repo: "https://github.com/tree-sitter-grammars/tree-sitter-markdown",
        rev: "41ff24a6c775492c543b09228aeb98d1cd2b3a0f",
        crate_name: "tree-sitter-md",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "json",
        ids: &["json"],
        symbol: "tree_sitter_json",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-json",
        rev: "ee35a6ebefcef0c5c416c0d1ccec7370cfca5a24",
        crate_name: "tree-sitter-json",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "python",
        ids: &["python"],
        symbol: "tree_sitter_python",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-python",
        rev: "293fdc02038ee2bf0e2e206711b69c90ac0d413f",
        crate_name: "tree-sitter-python",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "javascript",
        ids: &["javascript", "javascriptreact"],
        symbol: "tree_sitter_javascript",
        subdir: "",
        queries: &["queries/highlights.scm", "queries/highlights-jsx.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-javascript",
        rev: "44c892e0be055ac465d5eeddae6d3e194424e7de",
        crate_name: "tree-sitter-javascript",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "typescript",
        ids: &["typescript"],
        symbol: "tree_sitter_typescript",
        subdir: "typescript",
        queries: &["queries/highlights.scm"],
        extra_queries: &[ExtraQuery {
            pack: "javascript",
            path: "queries/highlights.scm",
        }],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-typescript",
        rev: "f975a621f4e7f532fe322e13c4f79495e0a7b2e7",
        crate_name: "tree-sitter-typescript",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "tsx",
        ids: &["typescriptreact"],
        symbol: "tree_sitter_tsx",
        subdir: "tsx",
        queries: &["queries/highlights.scm"],
        extra_queries: &[
            ExtraQuery {
                pack: "javascript",
                path: "queries/highlights.scm",
            },
            ExtraQuery {
                pack: "javascript",
                path: "queries/highlights-jsx.scm",
            },
        ],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-typescript",
        rev: "f975a621f4e7f532fe322e13c4f79495e0a7b2e7",
        crate_name: "tree-sitter-typescript",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "go",
        ids: &["go"],
        symbol: "tree_sitter_go",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-go",
        rev: "1547678a9da59885853f5f5cc8a99cc203fa2e2c",
        crate_name: "tree-sitter-go",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "bash",
        ids: &["shellscript"],
        symbol: "tree_sitter_bash",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-bash",
        rev: "a06c2e4415e9bc0346c6b86d401879ffb44058f7",
        crate_name: "tree-sitter-bash",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "c",
        ids: &["c"],
        symbol: "tree_sitter_c",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-c",
        rev: "b780e47fc780ddc8da13afa35a3f4ed5c157823d",
        crate_name: "tree-sitter-c",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "lua",
        ids: &["lua"],
        symbol: "tree_sitter_lua",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter-grammars/tree-sitter-lua",
        rev: "10fe0054734eec83049514ea2e718b2a56acd0c9",
        crate_name: "tree-sitter-lua",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "html",
        ids: &["html"],
        symbol: "tree_sitter_html",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-html",
        rev: "5a5ca8551a179998360b4a4ca2c0f366a35acc03",
        crate_name: "tree-sitter-html",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "css",
        ids: &["css"],
        symbol: "tree_sitter_css",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-css",
        rev: "dda5cfc5722c429eaba1c910ca32c2c0c5bb1a3f",
        crate_name: "tree-sitter-css",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "yaml",
        ids: &["yaml"],
        symbol: "tree_sitter_yaml",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter-grammars/tree-sitter-yaml",
        rev: "7708026449bed86239b1cd5bce6e3c34dbca6415",
        crate_name: "tree-sitter-yaml",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "ruby",
        ids: &["ruby"],
        symbol: "tree_sitter_ruby",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/tree-sitter/tree-sitter-ruby",
        rev: "71bd32fb7607035768799732addba884a37a6210",
        crate_name: "tree-sitter-ruby",
        strip_ruby_catch_all: true,
    },
    GrammarSpec {
        name: "fish",
        ids: &["fish"],
        symbol: "tree_sitter_fish",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/ram02z/tree-sitter-fish",
        rev: "aa074a0bacde8b5823c592574d7138f156a95776",
        crate_name: "tree-sitter-fish",
        strip_ruby_catch_all: false,
    },
    GrammarSpec {
        name: "dockerfile",
        ids: &["dockerfile"],
        symbol: "tree_sitter_containerfile",
        subdir: "",
        queries: &["queries/highlights.scm"],
        extra_queries: &[],
        inline: None,
        repo: "https://github.com/wharflab/tree-sitter-containerfile",
        rev: "1df9124b22a72dde8683aab6f762ff4857acfeab",
        crate_name: "tree-sitter-containerfile",
        strip_ruby_catch_all: false,
    },
];

/// Look up a catalog entry by pack name or LSP language id.
pub fn find(name_or_id: &str) -> Option<&'static GrammarSpec> {
    GRAMMARS
        .iter()
        .find(|g| g.name == name_or_id || g.ids.contains(&name_or_id))
}

/// The pack name to show in user hints (`:grammar install <name>`) for `id`.
pub fn pack_name_for_id(id: &str) -> Option<&'static str> {
    find(id).map(|g| g.name)
}

/// Whether `spec` is compiled directly into this binary via a `lang-*` feature.
#[allow(
    clippy::match_like_matches_macro,
    reason = "each arm depends on a separate cargo feature"
)]
pub fn is_builtin(spec: &GrammarSpec) -> bool {
    match spec.name {
        "rust" => cfg!(feature = "lang-rust"),
        "toml" => cfg!(feature = "lang-toml"),
        "markdown" => cfg!(feature = "lang-markdown"),
        "json" => cfg!(feature = "lang-json"),
        "python" => cfg!(feature = "lang-python"),
        "javascript" => cfg!(feature = "lang-javascript"),
        "typescript" | "tsx" => cfg!(feature = "lang-typescript"),
        "go" => cfg!(feature = "lang-go"),
        "bash" => cfg!(feature = "lang-bash"),
        "c" => cfg!(feature = "lang-c"),
        "lua" => cfg!(feature = "lang-lua"),
        "html" => cfg!(feature = "lang-html"),
        "css" => cfg!(feature = "lang-css"),
        "yaml" => cfg!(feature = "lang-yaml"),
        "ruby" => cfg!(feature = "lang-ruby"),
        "fish" => cfg!(feature = "lang-fish"),
        "dockerfile" => cfg!(feature = "lang-dockerfile"),
        _ => false,
    }
}

/// Installation status of one catalog grammar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrammarStatus {
    /// Compiled into the binary via a `lang-*` feature.
    BuiltIn,
    /// Installed as a pack on disk (with verified `parser.dylib` and `highlights.scm`).
    Installed,
    /// Present on disk but failed to load.
    Broken(String),
    /// Neither built in nor installed on disk.
    NotInstalled,
}

/// Check the status of `spec` in `dir`. When `verify` is true, also opens
/// `parser.dylib` to check the symbol and ABI version.
pub fn status(spec: &GrammarSpec, dir: Option<&Path>, verify: bool) -> GrammarStatus {
    if is_builtin(spec) {
        return GrammarStatus::BuiltIn;
    }
    let Some(dir) = dir else {
        return GrammarStatus::NotInstalled;
    };
    let lib = dir.join(spec.name).join("parser.dylib");
    if !lib.is_file() {
        return GrammarStatus::NotInstalled;
    }
    if !verify {
        return GrammarStatus::Installed;
    }
    match loader::load_pack(dir, spec.name, spec.symbol, spec.inline.map(|i| i.symbol)) {
        Ok(_) => GrammarStatus::Installed,
        Err(e) => GrammarStatus::Broken(e.to_string()),
    }
}

/// The `vibi --health` section for tree-sitter grammars.
pub fn health(dir: Option<&Path>) -> String {
    let dir_shown = dir.map_or_else(|| "(none)".to_string(), |d| d.display().to_string());
    let mut out = format!("Tree-sitter grammars (dir {dir_shown}):\n");
    for spec in GRAMMARS {
        let state = match status(spec, dir, true) {
            GrammarStatus::BuiltIn => "built-in".to_string(),
            GrammarStatus::Installed => "installed".to_string(),
            GrammarStatus::Broken(why) => format!("error: {why}"),
            GrammarStatus::NotInstalled => "not installed".to_string(),
        };
        let _ = writeln!(out, "  {:<12} {state}", spec.name);
    }
    out
}

/// A compact listing for `:grammar list`.
pub fn listing(dir: Option<&Path>) -> String {
    let dir_shown = dir.map_or_else(|| "(none)".to_string(), |d| d.display().to_string());
    let mut out = format!("Grammars ({dir_shown}):\n");
    for spec in GRAMMARS {
        let state = match status(spec, dir, false) {
            GrammarStatus::BuiltIn => "built-in",
            GrammarStatus::Installed => "installed",
            GrammarStatus::Broken(_) => "error",
            GrammarStatus::NotInstalled => "not installed",
        };
        let _ = writeln!(out, "  {:<12} {state}", spec.name);
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_matches_pack_name_and_lsp_id() {
        assert_eq!(find("bash").map(|g| g.name), Some("bash"));
        assert_eq!(find("shellscript").map(|g| g.name), Some("bash"));
        assert_eq!(find("typescriptreact").map(|g| g.name), Some("tsx"));
        assert_eq!(find("javascriptreact").map(|g| g.name), Some("javascript"));
        assert!(find("unknown-lang").is_none());
    }
}
