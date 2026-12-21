# Themes

Code: `src/ui/theme.rs` (`Theme`, `Palette`, scopes), `src/config/themes.rs` (the palettes and
`from_palette`), `src/term/probe.rs` (the terminal background), `src/ui/style.rs`
(`Color::to_256`).

## The rule: text uses the terminal's colors

The theme does not paint the text background or the text color. `Theme::text` is the empty style,
so a cell without other styles gets the terminal's default colors. vibi thus fits the terminal theme,
dark or light, with no seam at the edge of the window.

All other backgrounds (cursor line, status line, popups, selection, search matches) are **shades**:
colors between the background and the foreground of the palette.

```text
terminal background ──▶ resolve ──▶ palette (dark or light, bg = terminal background) ──▶ from_palette ──▶ Theme
```

## Dark or light

At start-up, `app::run_in_terminal` asks the terminal for its background (`probe::query_background`):

1. `VIBI_BACKGROUND=1e1e2e` in the environment wins. Use it when the terminal cannot answer, for
   example tmux without passthrough. `xtask shot` sets it from the `bg=` of the script header.
2. Else vibi sends `OSC 11 ; ?` and a Device Attributes query (`CSI c`), and reads the replies for
   at most 150 ms. Every terminal answers the DA query, so a terminal without OSC 11 costs one round
   trip, not the timeout.
3. `themes::resolve` picks the palette. With `ThemeChoice::Auto` (the default), a background with
   relative luminance under 0.5 is dark. Without a reply, the macOS appearance decides (`defaults
   read -g AppleInterfaceStyle`). The shades start from the terminal background, so the cursor line
   on a Solarized terminal is a Solarized shade.

`user_config.rs` can force a choice:

```rust
cfg.options.theme = ThemeChoice::Light;            // or Dark
cfg.options.theme = ThemeChoice::Custom(my_theme); // fn my_theme() -> Theme
```

A forced choice that does not match the terminal (light on a dark terminal) ignores the terminal
background for the shades.

## Palettes

`Palette` holds the base colors: `bg`, `fg`, `fg_dim`, `comment` and the accents `red`, `orange`,
`yellow`, `green`, `cyan`, `blue`, `purple`. The accents follow Tokyo Night (night and day), made
darker in the light palette so that each one has a contrast of at least 3:1 on a white background.
`tests/theme.rs` checks the contrast of the status line, messages, popups and diagnostics in both
themes.

To write a theme, write a palette and call `from_palette`:

```rust
fn my_theme() -> Theme {
    from_palette(&Palette { blue: (0x26, 0x8b, 0xd2), ..dark_palette(None) })
}
```

## Scopes

The UI parts are fields of `Theme` (`status_normal`, `popup_border`, `inlay_hint` …), so a missing style is a
compile error. Syntax colors are dotted scope names, as the tree-sitter queries name them
(`keyword`, `function.method`). `Theme::get(scope)` falls back to the parent: `function.method`,
then `function`, then the empty style. `Theme::inlay_hint` (also available as scope
`ui.virtual.inlay-hint`) uses the muted `comment` color in italics so virtual hints stay distinct
from code on both dark and light themes. The plan had UI parts as scopes too; fields are safer and
need no lookup on each cell.

The Markdown queries of the grammar crate use the names of Neovim. `Syntax::scope` turns them into
these scopes: `text.title` → `markup.heading`, `text.literal` → `markup.raw`, `text.emphasis` →
`markup.italic`, `text.strong` → `markup.bold`, `text.reference` → `markup.link`, `text.uri` →
`markup.link.url`.

## 24-bit color

`probe::truecolor` is true if `COLORTERM` is `truecolor` or `24bit`. Else the backend sends each
RGB color as the nearest of the 256 palette colors (`Color::to_256`, the cube and the grays; not
the 16 basic colors, because the terminal theme changes those). Apple Terminal gets the 256
colors.

## Pictures

![The dark theme on a dark terminal](screenshots/p3-theme-dark.png)

![The light theme on a light terminal](screenshots/p3-theme-light.png)
