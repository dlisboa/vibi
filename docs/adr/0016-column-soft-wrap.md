# ADR 0016: Keep column-based soft wrap

Status: accepted · 2026-12-21

## Context

With `:set wrap`, vibi splits a long line at the right edge of the window. The split falls on a
character, even in the middle of a word. Each continuation row starts at column 0.

Pull request #7 (branch `feat/smart-soft-wrap`, commit `71dc1ad`) added "smart" soft wrap:

- Break at word boundaries (`linebreak`).
- Indent continuation rows like the line (`breakindent`).
- Draw a `↪ ` marker before continuation rows (`wrap_indicator`).

It added `core::wrap` and changed rendering, `gj`/`gk`, the mouse, scrolling and the decorations.
The change was about 1200 lines, with three new options and two help pages.

## Decision

Keep column-based soft wrap. A row ends at the last cell that fits. A word can split across rows.
Continuation rows start at column 0, with no indent and no marker.

This is the default behavior of Neovim `wrap` without `linebreak`, `breakindent` and `showbreak`.
The user knows it, and wants vibi to match it.

Close pull request #7 without merging. The branch stays on the remote for reference.

## Consequences

- A long word can split in the middle. A wrapped row of indented code does not keep the indent.
- `render_wrapped`, `vertical_screen` (`gj`/`gk`), `app::mouse::text_pos` and
  `View::scroll_to_cursor_opts` keep one simple rule: row `n` starts at display column `n * width`.
  No shared layout module is needed.
- There are no `linebreak`, `breakindent` or `wrap_indicator` options.
- To add word-boundary wrap later, start from commit `71dc1ad`. Make it an option that is off by
  default, so the default stays the same as Neovim.
