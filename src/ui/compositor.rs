//! The compositor: layers over the editor view (popups, menus, pickers).
//!
//! ```text
//! layer 2   ┌ picker ┐        a key goes to the top layer first;
//! layer 1     ┌ which-key ┐    an Ignored key goes down;
//! base      editor view        the base is ui::render
//! ```
//!
//! `App` draws the base with `ui::render`, then each layer from the
//! bottom up. A layer can keep a key (`Consumed`), let it go to the layers
//! below and to the editor (`Ignored`), or close itself (`Close`, with or
//! without passing the key on).

use std::time::Instant;

use super::surface::Surface;
use crate::core::rect::Rect;
use crate::editor::Editor;
use crate::input::key::KeyEvent;

/// What a layer did with a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventResult {
    /// The layer used the key.
    Consumed,
    /// The layer did not use the key: pass it on.
    Ignored,
    /// Close the layer. `pass_on` is true if the key then goes on.
    Close {
        /// True if the key goes to the layers below and the editor.
        pass_on: bool,
    },
}

/// A layer of the UI.
pub trait Component: std::fmt::Debug {
    /// Draw the layer on `surface`, which covers `screen`.
    fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor);

    /// Handle a key.
    fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> EventResult;

    /// A name, so that the app can find a layer (for example "which-key").
    fn name(&self) -> &'static str;

    /// True if the layer no longer fits the editor state and must close,
    /// for example a completion menu after insert mode ends.
    fn is_stale(&self, _editor: &Editor) -> bool {
        false
    }

    /// Take the work of a background job, and start the work that is due
    /// at `now`. The app calls this after each event and from `tick`.
    fn poll(&mut self, _now: Instant) {}

    /// When `poll` has work that is due, for example a debounced search.
    fn deadline(&self) -> Option<Instant> {
        None
    }

    /// True while a background job of the layer runs.
    fn is_loading(&self) -> bool {
        false
    }
}

/// The stack of layers.
#[derive(Debug, Default)]
pub struct Compositor {
    layers: Vec<Box<dyn Component>>,
}

impl Compositor {
    /// Add a layer on top.
    pub fn push(&mut self, layer: Box<dyn Component>) {
        self.layers.push(layer);
    }

    /// Add a layer on top, in place of the layers with the same name.
    pub fn replace(&mut self, layer: impl Component + 'static) {
        self.layers.retain(|l| l.name() != layer.name());
        self.push(Box::new(layer));
    }

    /// Remove the layers that are stale (`Component::is_stale`).
    pub fn prune(&mut self, editor: &Editor) {
        self.layers.retain(|l| !l.is_stale(editor));
    }

    /// True if a layer with this name is open.
    pub fn has(&self, name: &str) -> bool {
        self.layers.iter().any(|l| l.name() == name)
    }

    /// True if no layer is open.
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// Poll each layer (`Component::poll`).
    pub fn poll(&mut self, now: Instant) {
        for layer in &mut self.layers {
            layer.poll(now);
        }
    }

    /// The first deadline of the layers.
    pub fn deadline(&self) -> Option<Instant> {
        self.layers.iter().filter_map(|l| l.deadline()).min()
    }

    /// True while a layer has a background job that runs.
    pub fn is_loading(&self) -> bool {
        self.layers.iter().any(|l| l.is_loading())
    }

    /// Draw all layers, bottom first.
    pub fn render(&self, screen: Rect, surface: &mut Surface, editor: &Editor) {
        for layer in &self.layers {
            layer.render(screen, surface, editor);
        }
    }

    /// Give `key` to the layers, top first. Return true if a layer kept it.
    pub fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> bool {
        let mut i = self.layers.len();
        while i > 0 {
            i -= 1;
            match self.layers[i].handle_key(key, editor) {
                EventResult::Consumed => return true,
                EventResult::Ignored => {}
                EventResult::Close { pass_on } => {
                    self.layers.remove(i);
                    if !pass_on {
                        return true;
                    }
                }
            }
        }
        false
    }
}
