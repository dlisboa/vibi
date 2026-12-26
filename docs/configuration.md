# Configuration

vibi has no configuration file. The configuration is Rust code (ADR
[0004](adr/0004-config-as-rust-code.md)). To change it, edit one file and rebuild.

## How to change a setting

1. Open `src/config/user_config.rs`.
2. Change the defaults in the function `user_config`:

   ```rust
   pub fn user_config(cfg: &mut Config) {
       cfg.options.tab_width = 2;
       cfg.options.scrolloff = 8;
       cfg.options.cursorline = false;
   }
   ```

3. Rebuild and install:

   ```sh
   cargo install --path .
   ```

A wrong field name or a wrong type is a compile error. You see the error before vibi starts.

## How it works

```mermaid
flowchart LR
  default["Config::default()<br/>options + theme"] --> user["user_config(&mut cfg)<br/>your changes"]
  user --> load["Config::load()"]
  load --> editor["Editor::new(config)"]
```

- `Config::default()` holds the defaults: `Options::default()` and `themes::default_dark()`.
- `Config::load()` takes the defaults and runs `user_config`. The binary uses `Config::load()`.
- Tests use `Config::default()`. A change in `user_config.rs` does not change test results.

## Options

`src/config/options.rs`:

| Field | Default | Meaning |
|---|---|---|
| `tab_width` | `4` | Default width of a tab stop, in cells. Opening a file auto-detects its space indent locally unless overridden with `:set ts`. |
| `expand_tab` | `false` | Default for `<Tab>` inserting spaces (`noexpandtab` by default). Opening a file auto-detects tabs or spaces locally unless overridden with `:set et` / `:set noet`. |
| `language_indent` | Ruby & JSON: `2` spaces | Per-language `LanguageIndent { tab_width, expand_tab }` defaults used when a file has no detected indent or `:set` override. |
| `scrolloff` | `5` | The minimum number of lines above and below the cursor. |
| `number` | `true` | Show line numbers. |
| `relative_number` | `false` | Show relative line numbers. |
| `cursorline` | `true` | Highlight the line of the cursor. |
| `match_brackets` | `true` | Highlight the bracket under the cursor and its match. |
| `indent_guides` | `false` | Show vertical indent guides (`│`) in leading whitespace. |
| `show_whitespace` | `false` | Show spaces (`·`), tabs (`→`) and line breaks (`⏎`). |
| `colorcolumn` | `None` | Highlight a 1-based vertical guide column. |
| `soft_wrap` | `false` | Wrap long lines onto multiple screen rows (`gj`/`gk`). |
| `text_width` | `None` | Maximum display width for `:reflow`, the `gq` fallback and insert-mode auto-wrap. |
| `auto_wrap` | `true` | Hard-wrap lines in insert mode when typing past `text_width`. |
| `autopairs` | `true` | Typing `(`, `[`, `{`, `"`, `'` or `` ` `` also inserts the closing char. Typing the closing char moves over it. |
| `auto_format` | `false` | Format the buffer before saving (`:w`, `:wq`, `:x`, `<C-s>`, `:wa`, `:wqa`). `:w!` bypasses it. |
| `mouse` | `true` | Click moves the cursor, drag selects, the wheel scrolls. Turn it off to give the mouse back to the terminal. |
| `editorconfig` | `true` | Load and apply `.editorconfig` files for each document. |
| `inline_diagnostics` | `CursorLine` | End-of-line `■ message`: `Off`, `CursorLine` or `All`. |
| `inlay_hints` | `false` | Show LSP inlay hints inline (`:set inlayhints`, temporary peek `<Space>i`). |
| `shell_popup` | `Center` | Where the `:sh` output popup goes: `Center`, or `AboveCmdline` (over the full width, at most a third of the screen). |
| `statusline` | `StatusLayout::default()` | Left, center and right `StatusSegment` lists. |
| `gutters` | `[Diagnostics, LineNumbers, Diff]` | Ordered `GutterKind` columns. |
| `esc_timeout_ms` | `25` | The wait after a lone Esc byte (see [terminal.md](terminal.md)). |
| `which_key_delay_ms` | `300` | The wait before the which-key popup (Phase 2). |

## EditorConfig

vibi reads `.editorconfig` files automatically when it opens a file or saves a new buffer to a path.
It walks ancestor directories up to `/`, stops at the first file whose preamble sets `root = true`,
and merges matching sections from farthest ancestor to nearest.

Each `Document` stores its own resolved `EditorConfig`. Global `Options` and other open buffers do
not change.

| Property | Effect |
|---|---|
| `indent_style` | `space` or `tab` for `<Tab>`, `>`, `<`, `=` and LSP formatting. |
| `indent_size` | Columns per indent level, or `tab` to follow `tab_width`. |
| `tab_width` | Columns per tab stop in display and motions. Defaults to numeric `indent_size`. |
| `end_of_line` | Line break written on save: `lf`, `crlf` or `cr`. |
| `insert_final_newline` | `true` ensures a final newline on save; `false` omits it. |
| `trim_trailing_whitespace` | `true` strips trailing spaces and tabs on save and in the buffer. |
| `charset` | `utf-8` strips a leading BOM; `utf-8-bom` writes a BOM; other charsets warn and keep UTF-8. |
| `max_line_length` | Stored on `Document::editorconfig` (`off` or `unset` clears it). |

Precedence, from lowest to highest:

1. Defaults and `user_config.rs` (including per-language `language_indent`).
2. Auto-detected indentation from the file.
3. `.editorconfig` for that buffer's path.
4. Runtime `:set` (`:set ts=2`, `:set noet`), which overrides the current buffer and updates the global default for buffers without `.editorconfig`.

To disable `.editorconfig` globally, set `cfg.options.editorconfig = false` in `user_config.rs` or
run `:set noeditorconfig` (`:set noec`).

## Theme

vibi picks a dark or light theme from the terminal background, and does not paint the text
background. `cfg.options.theme` forces a choice: `ThemeChoice::Dark`, `ThemeChoice::Light` or
`ThemeChoice::Custom(fn)`. To change one color, change the palette:

```rust
use crate::config::themes::{dark_palette, from_palette};

cfg.theme = from_palette(&Palette { blue: (0x26, 0x8b, 0xd2), ..dark_palette(None) });
cfg.options.theme = ThemeChoice::Dark;
```

[themes.md](themes.md) explains the palettes, the shades and the detection.

## Language servers

`cfg.lsp.servers` is a list of `config::lsp::ServerSpec`, in order of preference. For a file, vibi
uses the first spec for its language whose program is on `PATH`. `vibi --health` shows which
servers it finds.

```rust
use crate::config::lsp::ServerSpec;
use crate::obj;

// Use pylsp before the defaults for Python.
cfg.lsp.servers.insert(0, ServerSpec {
    languages: vec!["python"],
    command: vec!["pylsp".into()],
    roots: vec!["pyproject.toml", ".git"],
    init_options: None,
});

// Give rust-analyzer initialization options.
if let Some(ra) = cfg.lsp.servers.iter_mut().find(|s| s.program() == "rust-analyzer") {
    ra.init_options = Some(obj! { "checkOnSave" => false });
}

// No language servers at all.
cfg.lsp.servers.clear();
```

## Formatters

`cfg.formatters` is a list of `config::formatter::FormatterSpec`, in order of preference. Each
spec lists LSP `languageId`s, a command and arguments, and an optional per-language `auto_format`
override. The command reads text from stdin and writes formatted text to stdout.

Arguments may contain `{filepath}`, `{filedir}` or `{filename}`. vibi replaces them with the
absolute path, directory or file name of the buffer before spawning the formatter.

For a file, vibi picks the first spec for its language whose program is on `PATH`. When a language
has both an external formatter and a language server, the external formatter runs instead of the
server. `vibi --health` lists configured formatters and whether each program is on `PATH`.

```rust
use crate::config::formatter::FormatterSpec;

// Turn on format-on-save globally.
cfg.options.auto_format = true;

// Format Rust with rustfmt and TypeScript with Prettier.
cfg.formatters.push(FormatterSpec::new(&["rust"], &["rustfmt", "--edition", "2024"]));
cfg.formatters.push(
    FormatterSpec::new(
        &["typescript", "typescriptreact"],
        &["prettier", "--stdin-filepath", "{filepath}"],
    )
    .with_auto_format(false),
);
```

`:w!` (and `:wq!`, `:x!`, `:wa!`, `:wqa!`) writes without running auto-format.

## Filetypes by file name

`cfg.filetypes` maps a file name suffix to a language id
(`config::filetypes::Filetypes`). Use it for a file whose extension does not tell its language
(ADR [0014](adr/0014-filetype-override.md)).

```rust
cfg.filetypes.add(".yaml.tpl", "yaml");
cfg.filetypes.add(".jsonl", "json");
```

- A rule is a suffix, not a glob. vibi compares it with the end of the file name. The comparison is
  case-sensitive. A suffix that is equal to the full name matches: `.jsonl` matches a file with the
  name `.jsonl`.
- If more than one rule matches, the longest suffix wins. If two rules have the same suffix, the
  last rule wins.
- A rule wins over the built-in detection (extension, file name, `#!` line).
- vibi ignores a rule whose id it does not know, and uses the built-in detection. A known id has a
  grammar or is an id that the built-in detection gives (`cpp`, `javascriptreact`).

## Coming later

- Key bindings (Task 1.8): `cfg.keys.normal("<C-s>", &cmd::write)`. A binding refers to a command
  value, so a wrong command name is a compile error. A bad key notation fails at start-up, and a
  test checks each default binding.
- Syntax colors (Phase 3).
