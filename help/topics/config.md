# Configuration

vibi has no config file. Change `src/config/user_config.rs` and build vibi
again. A wrong command name is then a compile error, not a surprise at
start-up.

```rust
pub fn user_config(cfg: &mut Config) {
    cfg.options.tab_width = 2;
    cfg.keys.normal("<C-s>", &cmd::write);
}
```

You can change the options (|options|), the key bindings, the theme, the
external formatters (`cfg.formatters`) and the language servers (|lsp|).
Per-project `.editorconfig` files override defaults for each buffer
(|'editorconfig'|).

The theme is dark or light, from the background of your terminal. Text
keeps the terminal's own colors. To force one:

    cfg.options.theme = ThemeChoice::Light;

The repository file `docs/configuration.md`
has the details.
