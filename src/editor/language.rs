//! The language of a document, by file extension or shebang. The name is
//! the LSP `languageId`.

use std::path::Path;

use crate::core::comment::CommentSyntax;
use crate::core::indent::{IndentRules, KeywordBlocks};

/// Comment delimiters for the LSP language id `language`.
pub fn comment_syntax(language: Option<&str>) -> CommentSyntax {
    match language {
        Some("rust") => CommentSyntax {
            line: &["///", "//!", "//"],
            c_block: true,
        },
        Some(
            "c" | "cpp" | "javascript" | "javascriptreact" | "typescript" | "typescriptreact"
            | "go",
        ) => CommentSyntax {
            line: &["///", "//"],
            c_block: true,
        },
        Some("css") => CommentSyntax {
            line: &[],
            c_block: true,
        },
        Some("python" | "ruby" | "shellscript" | "toml" | "yaml" | "fish" | "dockerfile") => {
            CommentSyntax {
                line: &["#"],
                c_block: false,
            }
        }
        Some("lua") => CommentSyntax {
            line: &["---", "--"],
            c_block: false,
        },
        _ => CommentSyntax::default(),
    }
}

/// Auto-indent and `=` reindent rules for the LSP language id `language`.
pub fn indent_rules(language: Option<&str>) -> IndentRules {
    let comments = comment_syntax(language);
    match language {
        Some("python" | "yaml") => IndentRules {
            comments,
            colon_opens: true,
            single_quote_strings: true,
            ..IndentRules::default()
        },
        Some("c" | "cpp" | "go") => IndentRules {
            comments,
            switch_case: true,
            ..IndentRules::default()
        },
        Some("javascript" | "javascriptreact" | "typescript" | "typescriptreact") => IndentRules {
            comments,
            switch_case: true,
            single_quote_strings: true,
            ..IndentRules::default()
        },
        Some("ruby") => IndentRules {
            comments,
            single_quote_strings: true,
            keyword_blocks: KeywordBlocks::Ruby,
            ..IndentRules::default()
        },
        Some("lua") => IndentRules {
            comments,
            single_quote_strings: true,
            keyword_blocks: KeywordBlocks::Lua,
            ..IndentRules::default()
        },
        Some("shellscript") => IndentRules {
            comments,
            single_quote_strings: true,
            keyword_blocks: KeywordBlocks::Shell,
            ..IndentRules::default()
        },
        Some("fish") => IndentRules {
            comments,
            single_quote_strings: true,
            keyword_blocks: KeywordBlocks::Fish,
            ..IndentRules::default()
        },
        Some("css") => IndentRules {
            comments,
            single_quote_strings: true,
            ..IndentRules::default()
        },
        _ => IndentRules {
            comments,
            ..IndentRules::default()
        },
    }
}

/// The language of the file at `path` whose first line is `first_line`.
pub fn language_for(path: &Path, first_line: &str) -> Option<&'static str> {
    let by_extension = path
        .extension()
        .and_then(|e| e.to_str())
        .and_then(by_extension);
    by_extension
        .or_else(|| by_file_name(path))
        .or_else(|| by_shebang(first_line))
}

/// Files that have no extension, but a known name.
fn by_file_name(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    if name == "Dockerfile" || name == "Containerfile" || name.starts_with("Dockerfile.") {
        return Some("dockerfile");
    }
    Some(match name {
        "Gemfile" | "Rakefile" | "Guardfile" | "Capfile" | "Podfile" | "Brewfile"
        | "Vagrantfile" => "ruby",
        _ => return None,
    })
}

fn by_extension(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "typescriptreact",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "javascriptreact",
        "go" => "go",
        "py" | "pyi" => "python",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" => "cpp",
        "lua" => "lua",
        "md" | "markdown" => "markdown",
        "toml" => "toml",
        "json" | "jsonc" => "json",
        "css" | "scss" => "css",
        "html" | "htm" => "html",
        "sh" | "bash" | "zsh" => "shellscript",
        "yaml" | "yml" => "yaml",
        "fish" => "fish",
        "dockerfile" => "dockerfile",
        "rb" | "rake" | "gemspec" | "ru" => "ruby",
        _ => return None,
    })
}

/// The language of a `#!` line: the program name, or the argument of
/// `env`.
fn by_shebang(first_line: &str) -> Option<&'static str> {
    let rest = first_line.strip_prefix("#!")?;
    let mut words = rest.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|w| !w.starts_with('-'))?;
    }
    let program = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    Some(match program {
        "python" => "python",
        "sh" | "bash" | "zsh" | "dash" => "shellscript",
        "node" | "deno" => "javascript",
        "lua" => "lua",
        "ruby" => "ruby",
        "fish" => "fish",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_then_shebang() {
        assert_eq!(language_for(Path::new("a/main.rs"), ""), Some("rust"));
        assert_eq!(
            language_for(Path::new("x.tsx"), ""),
            Some("typescriptreact")
        );
        assert_eq!(
            language_for(Path::new("run"), "#!/usr/bin/env python3"),
            Some("python")
        );
        assert_eq!(
            language_for(Path::new("run"), "#!/bin/zsh -e"),
            Some("shellscript")
        );
        assert_eq!(language_for(Path::new("notes.txt"), "hello"), None);
        assert_eq!(language_for(Path::new("a/app.rb"), ""), Some("ruby"));
        assert_eq!(language_for(Path::new("c.fish"), ""), Some("fish"));
        assert_eq!(
            language_for(Path::new("x"), "#!/usr/bin/fish"),
            Some("fish")
        );
        for name in [
            "Dockerfile",
            "Containerfile",
            "Dockerfile.dev",
            "a.dockerfile",
        ] {
            assert_eq!(
                language_for(Path::new(name), ""),
                Some("dockerfile"),
                "{name}"
            );
        }
        assert_eq!(language_for(Path::new("Dockerfiles"), ""), None);
        assert_eq!(language_for(Path::new("x.gemspec"), ""), Some("ruby"));
        assert_eq!(language_for(Path::new("Gemfile"), ""), Some("ruby"));
        assert_eq!(language_for(Path::new("sub/Rakefile"), ""), Some("ruby"));
        assert_eq!(
            language_for(Path::new("run"), "#!/usr/bin/env ruby"),
            Some("ruby")
        );
    }

    #[test]
    fn ruby_files() {
        for name in [
            "a/app.rb",
            "tasks/db.rake",
            "x.gemspec",
            "config.ru",
            "Gemfile",
            "Rakefile",
            "Guardfile",
            "Capfile",
        ] {
            assert_eq!(language_for(Path::new(name), ""), Some("ruby"), "{name}");
        }
        for line in [
            "#!/usr/bin/ruby",
            "#!/usr/bin/env ruby",
            "#!/opt/bin/ruby3.3 -w",
        ] {
            assert_eq!(language_for(Path::new("run"), line), Some("ruby"), "{line}");
        }
    }
}
