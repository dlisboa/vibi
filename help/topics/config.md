# Configuration

vibi has no config file. Change `src/config/user_config.rs` and build vibi
again. A wrong command name is then a compile error, not a surprise at
start-up.

```rust
pub fn user_config(cfg: &mut Config) {
    cfg.options.tab_width = 2;
    cfg.language_indent("go", 4, false);
    cfg.language_indent("makefile", 8, false);
    cfg.keys.normal("<C-s>", &cmd::write);
}
```

You can change the options (|options|), the key bindings, the theme and
the language servers (|lsp|).

The theme is dark or light, from the background of your terminal. Text
keeps the terminal's own colors. To force one:

    cfg.options.theme = ThemeChoice::Light;

The repository file `docs/configuration.md`
has the details.
