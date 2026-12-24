//! The UI: draws the editor into a `Surface`. It reads the editor and
//! never changes it. See `docs/rendering.md`.

pub mod cmdline;
pub mod completion_grid;
pub mod compositor;
pub mod cursor;
pub mod editor_view;
pub mod error_box;
pub mod gutter;
mod highlight;
pub mod hover;
mod list;
pub mod markdown;
pub mod menu;
pub mod picker;
mod picker_matches;
mod picker_source;
pub mod popup;
pub mod render;
pub mod shell_output;
pub mod start_screen;
pub mod statusline;
pub mod style;
pub mod surface;
pub mod theme;
pub mod undo_graph;
pub mod undo_tree;
pub mod which_key;
