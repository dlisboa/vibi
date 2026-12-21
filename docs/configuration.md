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
| `tab_width` | `4` | The width of a tab stop, in cells. |
| `expand_tab` | `true` | `<Tab>` inserts spaces (Task 1.10). |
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
attaches every matching server whose program is on `PATH`, except that at most one server per
`fallback_group` attaches. Set `fallback_group: None` to run a server concurrently alongside other
servers (for example a linter, formatter or spell checker). `vibi --health` shows which servers
vibi finds and which ones share a fallback group.

```rust
use crate::config::lsp::ServerSpec;
use crate::obj;

// Prefer pylsp over the default Python fallback pair (basedpyright, pyright).
cfg.lsp.servers.insert(0, ServerSpec {
    languages: vec!["python"],
    command: vec!["pylsp".into()],
    roots: vec!["pyproject.toml", ".git"],
    init_options: None,
    fallback_group: Some("python"),
});

// Run ruff alongside the active Python language server.
cfg.lsp.servers.push(ServerSpec {
    languages: vec!["python"],
    command: vec!["ruff".into(), "server".into()],
    roots: vec!["pyproject.toml", ".git"],
    init_options: None,
    fallback_group: None,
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
