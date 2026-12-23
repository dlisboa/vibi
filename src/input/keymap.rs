//! Keymaps: a trie of key sequences for each mode.
//!
//! ```text
//! normal map (root group)
//! ├─ w ──────────── Motion(WordStart)
//! ├─ d ──────────── Operator(Delete)
//! ├─ f ──────────── AwaitChar(Find { forward, till: false })
//! └─ g  group "goto"
//!    └─ g ───────── Motion(FileStart)
//! ```
//!
//! A leaf holds an `Action`. A group holds children and a label. The
//! which-key popup (Phase 2) shows the children of a group with their
//! labels and docs. `Pending` walks the trie one key at a time.

use std::collections::BTreeMap;

use super::key::KeyEvent;
use super::notation::parse_keys;
use crate::commands::{Command, Operator};
use crate::core::motion::Motion;
use crate::core::textobject::TextObject;

/// What a key sequence that needs one more char does: `f{c}` or `r{c}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharTarget {
    /// `f`, `t`, `F`, `T`: the char is the search target.
    Find {
        /// True for `f` and `t`.
        forward: bool,
        /// True for `t` and `T`.
        till: bool,
    },
    /// A command that gets the char in `Context::char_arg`, for example `r`.
    Command(&'static Command),
    /// A command that gets two chars: `char_arg` and `char_arg2`
    /// (`cs{old}{new}`).
    TwoChars(&'static Command),
    /// `'` or `` ` ``: the char names a mark (`Motion::Mark`).
    Mark {
        /// True for `` ` ``: the exact position.
        exact: bool,
    },
}

impl CharTarget {
    fn doc(self) -> &'static str {
        match self {
            CharTarget::Command(c) | CharTarget::TwoChars(c) => c.doc,
            CharTarget::Mark { exact: false } => "Line of mark (')",
            CharTarget::Mark { exact: true } => "Position of mark (`)",
            CharTarget::Find { forward, till } => match (forward, till) {
                (true, false) => "Find char forward (f)",
                (true, true) => "Till char forward (t)",
                (false, false) => "Find char backward (F)",
                (false, true) => "Till char backward (T)",
            },
        }
    }
}

/// What a complete key sequence does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Run a command.
    Command(&'static Command),
    /// Move the cursor, or give the range of a pending operator.
    Motion(Motion),
    /// Start an operator. It waits for a motion.
    Operator(Operator),
    /// Wait for one more char.
    AwaitChar(CharTarget),
    /// A text object: after an operator it gives the range; in visual
    /// mode it sets the selection.
    TextObject {
        /// The object.
        obj: TextObject,
        /// True for `i…`, false for `a…`.
        inner: bool,
    },
    /// Open the search prompt (`/` if `forward`, else `?`). After an
    /// operator, the search gives the operator's range.
    Search {
        /// True for `/`.
        forward: bool,
    },
    /// `s` after an operator: `ss` is the surround operator on the line,
    /// `ds` and `cs` wait for the delimiter chars (see `Pending::surround`).
    /// In normal mode, `S` is the line form of the surround operator.
    Surround,
}

impl Action {
    /// A one-line description, for which-key and the reference docs.
    pub fn doc(&self) -> &'static str {
        match self {
            Action::Command(c) => c.doc,
            Action::Motion(m) => m.doc(),
            Action::Operator(op) => op.doc(),
            Action::AwaitChar(target) => target.doc(),
            Action::TextObject { obj, .. } => obj.doc(),
            Action::Surround => "Surround: ss{c}, S{c}, ds{c}, cs{old}{new}",
            Action::Search { forward: true } => "Search forward",
            Action::Search { forward: false } => "Search backward",
        }
    }
}

/// One node of the trie.
#[derive(Debug, Clone)]
pub enum Node {
    /// A complete sequence.
    Leaf(Action),
    /// A prefix, with the keys that can follow it.
    Group {
        /// The label for which-key, for example "goto".
        label: &'static str,
        /// The next keys.
        children: BTreeMap<KeyEvent, Node>,
    },
}

/// The result of a lookup.
#[derive(Debug, Clone, Copy)]
pub enum Lookup<'a> {
    /// The keys are a complete sequence.
    Found(&'a Action),
    /// The keys are a prefix of longer sequences.
    Prefix(&'a Node),
    /// No sequence starts with the keys.
    NotFound,
}

/// The keymap of one mode.
#[derive(Debug, Clone)]
pub struct Keymap {
    root: Node,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            root: Node::Group {
                label: "",
                children: BTreeMap::new(),
            },
        }
    }
}

impl Keymap {
    /// Bind the sequence `keys` (Vim notation) to `action`. A later binding
    /// replaces an earlier one.
    ///
    /// # Panics
    ///
    /// Panics if `keys` is not valid notation, is empty, or goes through
    /// an existing leaf. Key bindings are built at start-up, and a test
    /// builds the defaults, so a bad binding fails early.
    pub fn bind(&mut self, keys: &str, action: Action) {
        let seq = parse_keys(keys).unwrap_or_else(|e| panic!("bad key binding {keys:?}: {e}"));
        let (last, prefix) = seq
            .split_last()
            .unwrap_or_else(|| panic!("empty key binding"));
        let group = self.group_mut(prefix, keys);
        group.insert(*last, Node::Leaf(action));
    }

    /// Remove the binding or group at `keys`, if there is one.
    ///
    /// # Panics
    ///
    /// Panics as `bind` does.
    pub fn unbind(&mut self, keys: &str) {
        let seq = parse_keys(keys).unwrap_or_else(|e| panic!("bad key binding {keys:?}: {e}"));
        let (last, prefix) = seq
            .split_last()
            .unwrap_or_else(|| panic!("empty key binding"));
        self.group_mut(prefix, keys).remove(last);
    }

    /// Give the group at `keys` a label for which-key.
    ///
    /// # Panics
    ///
    /// Panics as `bind` does.
    pub fn label(&mut self, keys: &str, label: &'static str) {
        let seq = parse_keys(keys).unwrap_or_else(|e| panic!("bad key binding {keys:?}: {e}"));
        let (last, prefix) = seq
            .split_last()
            .unwrap_or_else(|| panic!("empty key binding"));
        let parent = self.group_mut(prefix, keys);
        let node = parent.entry(*last).or_insert_with(|| Node::Group {
            label,
            children: BTreeMap::new(),
        });
        if let Node::Group { label: l, .. } = node {
            *l = label;
        }
    }

    /// The children of the group at `prefix`. Missing groups are created.
    fn group_mut(&mut self, prefix: &[KeyEvent], keys: &str) -> &mut BTreeMap<KeyEvent, Node> {
        let mut node = &mut self.root;
        for key in prefix {
            let Node::Group { children, .. } = node else {
                panic!("key binding {keys:?} goes through a complete sequence");
            };
            node = children.entry(*key).or_insert_with(|| Node::Group {
                label: "",
                children: BTreeMap::new(),
            });
        }
        match node {
            Node::Group { children, .. } => children,
            Node::Leaf(_) => panic!("key binding {keys:?} goes through a complete sequence"),
        }
    }

    /// The root group of the keymap.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Look up a key sequence.
    pub fn lookup(&self, keys: &[KeyEvent]) -> Lookup<'_> {
        let mut node = &self.root;
        for key in keys {
            let Node::Group { children, .. } = node else {
                return Lookup::NotFound;
            };
            match children.get(key) {
                Some(child) => node = child,
                None => return Lookup::NotFound,
            }
        }
        match node {
            Node::Leaf(action) => Lookup::Found(action),
            group @ Node::Group { .. } => Lookup::Prefix(group),
        }
    }

    /// All complete sequences and their actions, in key order. For the
    /// generated docs and the binding test.
    pub fn bindings(&self) -> Vec<(Vec<KeyEvent>, Action)> {
        let mut out = Vec::new();
        collect(&self.root, &mut Vec::new(), &mut out);
        out
    }
}

fn collect(node: &Node, path: &mut Vec<KeyEvent>, out: &mut Vec<(Vec<KeyEvent>, Action)>) {
    match node {
        Node::Leaf(action) => out.push((path.clone(), *action)),
        Node::Group { children, .. } => {
            for (key, child) in children {
                path.push(*key);
                collect(child, path, out);
                path.pop();
            }
        }
    }
}

/// The keymaps of all modes.
#[derive(Debug, Clone, Default)]
pub struct Keymaps {
    /// Normal mode.
    pub normal: Keymap,
    /// After an operator: the motions and text objects.
    pub operator_pending: Keymap,
    /// Insert mode (Task 1.10).
    pub insert: Keymap,
    /// Command-line mode (Task 1.10).
    pub command: Keymap,
    /// The visual modes: motions move the head, operators act at once.
    pub visual: Keymap,
}

impl Keymaps {
    /// Bind `keys` in normal mode to `command`. For `user_config.rs`.
    pub fn normal(&mut self, keys: &str, command: &'static Command) {
        self.normal.bind(keys, Action::Command(command));
    }

    /// Bind `keys` in insert mode to `command`. For `user_config.rs`.
    pub fn insert(&mut self, keys: &str, command: &'static Command) {
        self.insert.bind(keys, Action::Command(command));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::default_keys::default_keymaps;
    use crate::input::notation::key;

    #[test]
    fn lookup_found_prefix_and_not_found() {
        let maps = default_keymaps();
        assert!(matches!(
            maps.normal.lookup(&[key("w")]),
            Lookup::Found(Action::Motion(_))
        ));
        assert!(matches!(maps.normal.lookup(&[key("g")]), Lookup::Prefix(_)));
        assert!(matches!(
            maps.normal.lookup(&[key("g"), key("g")]),
            Lookup::Found(_)
        ));
        assert!(matches!(maps.normal.lookup(&[key("Q")]), Lookup::NotFound));
    }

    #[test]
    fn every_default_binding_parses_and_round_trips() {
        let maps = default_keymaps();
        for map in [
            &maps.normal,
            &maps.operator_pending,
            &maps.insert,
            &maps.command,
        ] {
            for (keys, action) in map.bindings() {
                let notation: String = keys.iter().map(ToString::to_string).collect();
                assert!(
                    matches!(map.lookup(&keys), Lookup::Found(a) if *a == action),
                    "{notation}"
                );
            }
        }
        assert!(maps.normal.bindings().len() > 20);
    }

    #[test]
    #[should_panic(expected = "goes through a complete sequence")]
    fn binding_through_a_leaf_panics() {
        let mut map = default_keymaps().normal;
        map.bind("wx", Action::Motion(Motion::Left));
    }
}
