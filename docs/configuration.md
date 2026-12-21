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
| `tab_width` | `4` | The default width of a tab stop, in cells. |
| `expand_tab` | `true` | `<Tab>` inserts spaces by default. |
| `per_language` | empty | Per-language `tab_width` and `expand_tab` overrides (`BTreeMap<&'static str, IndentConfig>`). |
| `scrolloff` | `5` | The minimum number of lines above and below the cursor. |
| `number` | `true` | Show line numbers. |
| `relative_number` | `false` | Show relative line numbers. |
| `cursorline` | `true` | Highlight the line of the cursor. |
| `match_brackets` | `true` | Highlight the bracket under the cursor and its match. |
| `indent_guides` | `false` | Show vertical indent guides (`│`) in leading whitespace. |
| `show_whitespace` | `false` | Show spaces (`·`), tabs (`→`) and line breaks (`⏎`). |
| `colorcolumn` | `None` | Highlight a 1-based vertical guide column. |
| `soft_wrap` | `false` | Wrap long lines onto multiple screen rows (`gj`/`gk`). |
| `autopairs` | `true` | Typing `(`, `[`, `{`, `"`, `'` or `` ` `` also inserts the closing char. Typing the closing char moves over it. |
| `mouse` | `true` | Click moves the cursor, drag selects, the wheel scrolls. Turn it off to give the mouse back to the terminal. |
| `inline_diagnostics` | `CursorLine` | End-of-line `■ message`: `Off`, `CursorLine` or `All`. |
| `shell_popup` | `Center` | Where the `:sh` output popup goes: `Center`, or `AboveCmdline` (over the full width, at most a third of the screen). |
| `statusline` | `StatusLayout::default()` | Left, center and right `StatusSegment` lists. |
| `gutters` | `[Diagnostics, LineNumbers, Diff]` | Ordered `GutterKind` columns. |
| `esc_timeout_ms` | `25` | The wait after a lone Esc byte (see [terminal.md](terminal.md)). |
| `which_key_delay_ms` | `300` | The wait before the which-key popup (Phase 2). |

## Per-language indentation

You can set `tab_width` and `expand_tab` per language in `user_config.rs`. Keys are LSP language ids (`"go"`, `"makefile"`, `"ruby"`, `"python"`, `"rust"`, …).

```rust
use crate::config::options::IndentConfig;

pub fn user_config(cfg: &mut Config) {
    cfg.language_indent("go", 4, false);
    cfg.language_indent("makefile", 8, false);
    cfg.language_indent("ruby", 2, true);

    // Override one field and inherit the other from the global options.
    cfg.options.per_language.insert(
        "python",
        IndentConfig {
            tab_width: Some(4),
            expand_tab: None,
        },
    );
}
```

For each buffer, vibi resolves `tab_width` and `expand_tab` in this order:

1. A buffer-local override set at runtime with `:set ts=N` or `:set et` (`Document::indent`).
2. A per-language entry in `Options::per_language` for the buffer's language (`Document::language`).
3. The global `Options::tab_width` or `Options::expand_tab`.

`Options::default().per_language` is empty. Every split window renders with its own buffer's tab width.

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

## Coming later

- Key bindings (Task 1.8): `cfg.keys.normal("<C-s>", &cmd::write)`. A binding refers to a command
  value, so a wrong command name is a compile error. A bad key notation fails at start-up, and a
  test checks each default binding.
- Syntax colors (Phase 3).
