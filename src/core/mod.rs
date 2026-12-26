//! Pure text algorithms. This layer has no I/O and imports nothing from
//! the rest of vibi. See `docs/text-model.md` and `docs/rope.md`.

pub mod autopair;
pub mod bracket;
pub mod case;
pub mod change;
pub mod changeset;
pub mod chars;
pub mod comment;
pub mod cursor;
pub mod cycle;
pub mod editorconfig;
pub mod grapheme;
pub mod grid;
pub mod history;
pub mod indent;
pub mod line_ending;
pub mod motion;
pub mod op_range;
pub mod position;
pub mod rect;
pub mod reflow;
pub mod search;
pub mod selection;
pub mod surround;
pub mod textobject;
pub mod widen;
pub mod width;
