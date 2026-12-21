<div align="center">

# vibi

**A terminal editor that moves like vi and feels like Helix.**

Written in Rust · for macOS · configured by editing Rust

![vibe coded](https://img.shields.io/badge/vibe-coded-ff69b4)
![status](https://img.shields.io/badge/status-experimental-orange)
![platform](https://img.shields.io/badge/platform-macOS%2027%2B-lightgrey)
![rust](https://img.shields.io/badge/Rust-2024-b7410e)

<img src="docs/screenshots/readme-editing.png" alt="vibi editing src/main.rs: Rust syntax colors, a search match, a linewise visual selection and the status line" width="860">

<sub>vibi editing its own <code>src/main.rs</code>: tree-sitter colors, a search match, a visual selection, git branch and LSP in the status line.</sub>

</div>

---

> **A note on the name.** vibi was briefly called `lvi`. You may still see the old name in old
> commits, branches and pull requests. GitHub redirects the old repository URL.

## Read this first

> **vibi is a fully vibe-coded, experimental editor, tailored to my own preferences.**

I did not write it line by line. I described what I wanted, an AI wrote the code, and I steered:
a spec, a plan, tests first, review, repeat. It is a playground for seeing how far that way of
working goes, and an editor that I actually use.

What that means for you:

- **It is built for one person's taste.** My keys, my defaults, my opinions. Where vi and Helix
  disagree, vi wins, because that is what my fingers know.
- **macOS only** (macOS 27+, Apple Silicon). No Linux, no Windows, and no plans for them.
- **No plugins and no config language.** You change `src/config/user_config.rs` and rebuild.
- **It is experimental.** It has bugs, and it can change without notice. Keep your work saved,
  and keep another editor close.

If you like the idea, fork it and make it yours. That is exactly how it is meant to be used.

## What it is

vibi keeps **vi's grammar**: `[count][operator][count]motion`, modes, registers, `.`, macros, marks
and ex commands (`:w`, `:s`, `:g`, `:vsp`, `:!`), with the Neovim window model on top. From
**Helix** it takes the parts that need no setup: a language server client, surround, a which-key
popup, multiple cursors, syntax-aware selection widening, and a good-looking default UI.

| | |
|---|---|
| **vi, for real** | Operators and motions, text objects, visual modes (`v`, `V`, `<C-v>`), registers, macros, dot repeat, marks, the jump list. |
| **Windows** | `:sp`, `:vsp`, `<C-w>`, or `<Space>w`: several views of one buffer. |
| **LSP built in** | Definition, references, hover, rename, code actions, completion, diagnostics, formatting. It starts the server if it is on your `PATH` (`rust-analyzer`, `gopls`, `typescript-language-server`, `pyright`, `clangd`, `ruby-lsp` and more). `vibi --health` lists them. |
| **Syntax colors** | tree-sitter grammars loaded at run time (`:grammar install` or `cargo xtask grammars`) for Rust, TOML, Markdown, JSON, Python, JavaScript, TypeScript, Go, Bash, Fish, C, Lua, HTML, CSS, YAML, Ruby, Dockerfile and custom packs. |
| **Surround** | `ys`, `ds`, `cs` and visual `S`, without a plugin. |
| **Multiple cursors** | `<C-n>` picks the next match, `<A-n>` picks them all, `<A-j>` adds a cursor below. |
| **Widen the selection** | `<C-9>` (or `<A-o>`) grows the selection by syntax node, `<C-0>` (or `<A-i>`) shrinks it. |
| **Which-key** | Pause after `<Space>` or `g` and a popup lists what comes next. |
| **Pickers** | Fuzzy pickers for files, recent files, buffers, symbols, diagnostics, the jump list and live grep, with a highlighted preview. |
| **Live `:s`** | See the substitution on screen while you type it. |
| **Looks good by default** | Dark and light themes that follow your terminal. No Nerd Fonts, no setup. |
| **Fast and small** | 2.9 MB binary; ~15 ms (`--startuptime`) to the first highlighted frame on a Rust file. A 10 MB file takes 35 MB of memory. |

Built on a rope (`ropey`) with changesets and an undo history, a hand-written terminal layer, and
very few dependencies.

## Try it

You need a Rust toolchain and the Xcode command-line tools.

```sh
git clone https://github.com/dlisboa/vibi
cd vibi
cargo build --release
cargo xtask grammars     # build runtime tree-sitter packs (or run :grammar install inside vibi)
./target/release/vibi src/main.rs
```

To install it as `vibi` on your `PATH`:

```sh
cargo install --path .
```

Inside the editor, `:help` has a page for every command, key, option and flag. Start with
`:help notation`.

## Make it yours

There is no config file. Your configuration is one Rust function, so a wrong option name is a
compile error, not a silent mistake:

```rust
// src/config/user_config.rs
pub fn user_config(cfg: &mut Config) {
    cfg.options.tab_width = 2;
    cfg.options.relative_number = true;
    cfg.options.theme = ThemeChoice::Light;
    cfg.keys.normal("<C-s>", &cmd::write);
}
```

Rebuild with `cargo install --path .`. See [docs/configuration.md](docs/configuration.md) and
[docs/themes.md](docs/themes.md).

## How it is built

The way it is made is part of the experiment:

- **Spec first.** The design is in
  [`docs/superpowers/specs/`](docs/superpowers/specs/2026-12-11-vibi-design.md), and each phase has
  a [plan](docs/superpowers/plans/2026-12-11-vibi.md) with checkboxes.
- **Tests first.** A pure core with table tests, a headless harness that runs the real app, and a
  real binary in a pty. Screenshots come from the real binary too (`cargo xtask gallery`).
- **Written down.** Every decision has an [ADR](docs/adr/), and the docs are in plain, simple
  English: [docs/README.md](docs/README.md) is the map.
- **Small steps.** One commit for each task, with a message that explains why.

```sh
cargo xtask check   # format check, clippy -D warnings, all tests, docs up to date
```

## Status

**v1.0.0.** The full vi command set, ex commands and windows, surround, multiple cursors, the LSP
client, tree-sitter highlighting, pickers, themes and the which-key popup are in. Known limits
are in [docs/known-issues.md](docs/known-issues.md), and the numbers are in
[docs/benchmarks.md](docs/benchmarks.md).

## Thanks

To **vi** and **Neovim** for the grammar, and to **Helix** for showing how good an editor can feel
with nothing to set up. vibi is a love letter to both, written by a machine.
