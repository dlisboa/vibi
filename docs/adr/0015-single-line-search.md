# ADR 0015: Keep search patterns single-line

Status: accepted · 2026-12-21

## Context

ADR 0006 introduced regex search one line at a time, and `docs/known-issues.md` listed single-line
search as an open limit. Supporting patterns that cross line breaks adds significant complexity
across the codebase:

- `core::search` must scan across the whole rope or maintain overlapping line-aligned windows for
  large buffers, handle `(?m)` anchors, exclude trailing newlines and map byte spans back to char
  indices.
- `ui::editor_view` must precompute visible matches with off-screen context and clip multi-line
  spans across rows, empty middle lines and live `:s` previews.
- `commands::search`, `:s` and `:g` must handle matches that start on a line break or span multiple
  lines without breaking normal-mode cursor clamping or per-line range semantics.

Multi-line searches are rarely needed in daily editing. Paying this ongoing maintenance cost for a
feature with so little use does not fit vibi's goal of a small, simple codebase.

## Decision

Keep search patterns single-line. `/`, `?`, `n`, `N`, search highlighting, match counts, `:s` and
`:g` continue to match one line at a time, without line endings.

Do not implement multi-line pattern matching.

## Consequences

- A pattern with `\n`, `\s+`, `(?s)` or a negated class never matches across a line break.
- `core::search`, `ui::editor_view`, `ui::statusline`, `:s` and `:g` stay small and line-scoped,
  with no whole-rope copies or windowed-search edge cases.
- Replacing text with a line break in `:s` (`\r` or `\n` in the replacement) continues to work.
- For the rare case where a multi-line search or edit is needed, use visual mode, external tools
  (such as `rg -U` or a shell filter `:%!`), or split the change into single-line steps.
