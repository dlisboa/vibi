//! Undo history: a tree of revisions. One step is one `u`.
//!
//! An edit gives a `ChangeSet` and its inverse. `History` stores the pairs
//! in **steps**. One step is what one `u` undoes. For example, all typing
//! from `i` to `Esc` is one step, as in vi.
//!
//! ```text
//!   begin_step(cursors)          ┐
//!   record(forward, inverse)     │  one step: [(fwd, inv), (fwd, inv), …]
//!   record(forward, inverse)     │  + cursors before and after
//!   end_step(cursors)            ┘
//! ```
//!
//! Two kinds of callers keep a step open:
//!
//! - A command that makes several changes wraps them in `begin_step` and
//!   `end_step` in the same function. These calls nest and are always in
//!   pairs: `:g` opens a step, and each `J` that it runs opens and closes
//!   a nested level.
//! - Insert and replace mode keep the step open over many keys. They call
//!   `begin_session` when they start and `end_session` on `<Esc>`. A
//!   session is a flag, not a level: a second `begin_session` (`o` opens
//!   one, then starts insert mode) does nothing. The step closes when the
//!   session ends and no `begin_step` level is open.
//!
//! **The tree.** A closed step becomes a **revision**: a node with its
//! parent, its children and its changes. Revision 0 is the root: the text
//! at load. The number of a revision is its index in `revisions`, so the
//! numbers count up in the order of the changes (the sequence number, as
//! in Vim). A parent always has a smaller number than its children.
//!
//! ```text
//!   0 ── 1 ── 2 ── 3          u u (current = 1), then a new change:
//!             │
//!             └─── 4  ← current
//! ```
//!
//! - `u` goes to the parent: apply the inverses of the current revision
//!   in reverse order.
//! - `<C-r>` goes to `last_child`: the child that the last `u` came from,
//!   or the newest child. A change after an undo adds a new child, so the
//!   old branch stays in the tree.
//! - `jump` goes to any revision: up to the common ancestor with
//!   inverses, then down with the forward changesets. `earlier` and
//!   `later` (`g-`, `g+`) jump to the revision with the next lower or
//!   higher number, across branches.
//!
//! The tree stores changesets only, not texts. `text_at` builds the text
//! of any revision from the current text: clone the rope (the clone
//! shares all nodes) and apply the changesets on the path.
//!
//! `revision()` is the number of the current revision. A document compares
//! it with the revision at its last save to compute "modified". A new
//! change always gets a new number, and an undo back to the saved revision
//! makes the document not modified again.

use std::ops::Range;
use std::time::Instant;

use ropey::Rope;

use crate::core::changeset::{Assoc, ChangeSet};
use crate::core::cursor::Cursors;

/// One undo unit: the changes, and the cursors before and after them.
#[derive(Debug, Clone)]
struct Step {
    changes: Vec<(ChangeSet, ChangeSet)>,
    cursors_before: Cursors,
    cursors_after: Cursors,
}

/// One node of the tree: the text after a step. See the module doc.
#[derive(Debug, Clone)]
struct Revision {
    parent: usize,
    children: Vec<usize>,
    /// The child that redo goes to.
    last_child: Option<usize>,
    /// When the step closed. `None` until `History::stamp`.
    time: Option<Instant>,
    step: Step,
}

/// Changes applied by an undo, a redo or a jump, and the cursors to show.
pub type Travel = (Cursors, Vec<ChangeSet>);

/// The undo tree of one document. See the module doc.
#[derive(Debug)]
pub struct History {
    revisions: Vec<Revision>,
    current: usize,
    open: Option<Step>,
    depth: usize,
    session: bool,
    /// The revisions from this index on have no time yet.
    stamped: usize,
}

impl Default for History {
    fn default() -> Self {
        let root = Revision {
            parent: 0,
            children: Vec::new(),
            last_child: None,
            time: None,
            step: Step {
                changes: Vec::new(),
                cursors_before: Cursors::single(0),
                cursors_after: Cursors::single(0),
            },
        };
        Self {
            revisions: vec![root],
            current: 0,
            open: None,
            depth: 0,
            session: false,
            stamped: 0,
        }
    }
}

impl History {
    /// Start a step. If a step is already open, the new one is nested: it
    /// joins the outer step, and only the matching outermost `end_step`
    /// closes it.
    pub fn begin_step(&mut self, cursors: &Cursors) {
        self.depth += 1;
        self.open_step(cursors);
    }

    /// Start a session (insert or replace mode): keep the step open until
    /// `end_session`. Open a step if none is open. In a session, this
    /// does nothing.
    pub fn begin_session(&mut self, cursors: &Cursors) {
        self.session = true;
        self.open_step(cursors);
    }

    /// End the session. Close the step if no `begin_step` level is open.
    pub fn end_session(&mut self, cursors: &Cursors) {
        self.session = false;
        if self.depth == 0 {
            self.commit(cursors);
        }
    }

    /// True if a session is open.
    pub fn in_session(&self) -> bool {
        self.session
    }

    fn open_step(&mut self, cursors: &Cursors) {
        if self.open.is_none() {
            self.open = Some(Step {
                changes: Vec::new(),
                cursors_before: cursors.clone(),
                cursors_after: cursors.clone(),
            });
        }
    }

    /// True if a step is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// True if the open step has changes. They are in the text, but no
    /// revision has them yet: `revision` changes when the step closes.
    pub fn has_open_changes(&self) -> bool {
        self.open.as_ref().is_some_and(|s| !s.changes.is_empty())
    }

    /// Add one change to the open step. `inverse` must undo `forward`.
    ///
    /// # Panics
    ///
    /// Panics if no step is open. `Document::apply` opens one when needed.
    pub fn record(&mut self, forward: ChangeSet, inverse: ChangeSet) {
        let step = self
            .open
            .as_mut()
            .expect("record() needs begin_step() first");
        step.changes.push((forward, inverse));
    }

    /// Close one level of the open step. The outermost level closes the
    /// step, unless a session is open. A step without changes is dropped.
    pub fn end_step(&mut self, cursors: &Cursors) {
        self.depth = self.depth.saturating_sub(1);
        if self.depth == 0 && !self.session {
            self.commit(cursors);
        }
    }

    /// Close the open step, if any, with `cursors` as its end cursors. The
    /// step becomes a new child of the current revision, and the current
    /// revision.
    fn commit(&mut self, cursors: &Cursors) {
        let Some(mut step) = self.open.take() else {
            return;
        };
        if step.changes.is_empty() {
            return;
        }
        step.cursors_after = cursors.clone();
        let id = self.revisions.len();
        self.revisions.push(Revision {
            parent: self.current,
            children: Vec::new(),
            last_child: None,
            time: None,
            step,
        });
        let parent = &mut self.revisions[self.current];
        parent.children.push(id);
        parent.last_child = Some(id);
        self.current = id;
    }

    /// Close the open step now, with its start cursors as its end cursors.
    /// End all `begin_step` levels and the session.
    pub fn close(&mut self) {
        self.session = false;
        self.close_step();
    }

    /// Close the open step now and end all `begin_step` levels, but keep
    /// the session. An undo in insert mode (`<C-o>u`) uses this: the
    /// typing after it is again one step, until `<Esc>`.
    fn close_step(&mut self) {
        self.depth = 0;
        if let Some(step) = &self.open {
            let cursors = step.cursors_before.clone();
            self.commit(&cursors);
        }
    }

    /// Undo the current revision on `text`: go to its parent. Return the
    /// cursors from before the step and the changesets that were applied,
    /// in order, or `None` at the root. The caller maps other positions
    /// through the changesets.
    ///
    /// If a step is open, close it first. A session stays open.
    pub fn undo(&mut self, text: &mut Rope) -> Option<Travel> {
        self.close_step();
        (self.current != 0).then(|| self.jump_to(self.parent_of(self.current), text))
    }

    /// Redo: go to the child that the last undo came from (or the newest
    /// child). Return the cursors from after its step and the applied
    /// changesets, or `None` if the current revision has no child.
    pub fn redo(&mut self, text: &mut Rope) -> Option<Travel> {
        self.close_step();
        let child = self.revisions[self.current].last_child?;
        Some(self.jump_to(child, text))
    }

    /// Go to revision `target` on `text`, across branches. Return `None`
    /// if `target` does not exist or is the current revision.
    pub fn jump(&mut self, target: usize, text: &mut Rope) -> Option<Travel> {
        self.close_step();
        (target < self.revisions.len() && target != self.current)
            .then(|| self.jump_to(target, text))
    }

    /// `g-`: go `count` revisions back in time, by number.
    pub fn earlier(&mut self, count: usize, text: &mut Rope) -> Option<Travel> {
        self.close_step();
        self.jump(self.current.saturating_sub(count), text)
    }

    /// `g+`: go `count` revisions forward in time, by number.
    pub fn later(&mut self, count: usize, text: &mut Rope) -> Option<Travel> {
        self.close_step();
        let last = self.revisions.len() - 1;
        self.jump(self.current.saturating_add(count).min(last), text)
    }

    /// Walk from the current revision to `target`. Each node on the path
    /// up is undone, each node on the path down is redone. The parents on
    /// the path point their `last_child` at the path, so that redo
    /// follows it again. The cursors are those of the last step: from
    /// before an undone step, from after a redone step.
    fn jump_to(&mut self, target: usize, text: &mut Rope) -> Travel {
        let (ups, downs) = self.path(self.current, target);
        let mut applied = Vec::new();
        let mut cursors = Cursors::single(0);
        for node in ups {
            cursors = self.walk(node, false, text, &mut applied);
        }
        for node in downs {
            cursors = self.walk(node, true, text, &mut applied);
        }
        self.current = target;
        (cursors, applied)
    }

    /// Redo (`forward`) or undo the step of `node` on `text`. Add the
    /// changesets to `applied`, and return the cursors after the walk.
    fn walk(
        &mut self,
        node: usize,
        forward: bool,
        text: &mut Rope,
        applied: &mut Vec<ChangeSet>,
    ) -> Cursors {
        let parent = self.parent_of(node);
        self.revisions[parent].last_child = Some(node);
        let step = &self.revisions[node].step;
        let start = applied.len();
        if forward {
            applied.extend(step.changes.iter().map(|(f, _)| f.clone()));
        } else {
            applied.extend(step.changes.iter().rev().map(|(_, i)| i.clone()));
        }
        for cs in &applied[start..] {
            cs.apply(text);
        }
        if forward {
            step.cursors_after.clone()
        } else {
            step.cursors_before.clone()
        }
    }

    /// The path from `from` to `to`: the revisions to undo, from `from`
    /// up, and the revisions to redo, from the top down. A parent has a
    /// smaller number than its child, so the walk moves the larger one up
    /// until the two meet at the common ancestor.
    fn path(&self, from: usize, to: usize) -> (Vec<usize>, Vec<usize>) {
        let (mut a, mut b) = (from, to);
        let (mut ups, mut downs) = (Vec::new(), Vec::new());
        while a != b {
            if a > b {
                ups.push(a);
                a = self.parent_of(a);
            } else {
                downs.push(b);
                b = self.parent_of(b);
            }
        }
        downs.reverse();
        (ups, downs)
    }

    /// The number of the current revision. 0 is the text at load.
    pub fn revision(&self) -> usize {
        self.current
    }

    /// The number of revisions, with the root.
    pub fn len(&self) -> usize {
        self.revisions.len()
    }

    /// True if no change was made: only the root exists.
    pub fn is_empty(&self) -> bool {
        self.revisions.len() == 1
    }

    /// The parent of revision `id`. The root is its own parent.
    ///
    /// # Panics
    ///
    /// Panics if `id` does not exist.
    pub fn parent_of(&self, id: usize) -> usize {
        self.revisions[id].parent
    }

    /// The children of revision `id`, oldest first.
    ///
    /// # Panics
    ///
    /// Panics if `id` does not exist.
    pub fn children(&self, id: usize) -> &[usize] {
        &self.revisions[id].children
    }

    /// When revision `id` was made, or `None` before `stamp` (and for the
    /// root).
    pub fn time(&self, id: usize) -> Option<Instant> {
        self.revisions.get(id).and_then(|r| r.time)
    }

    /// Give the time `now` to each revision that has no time yet. The app
    /// calls this after each event, with its clock: the core has no clock.
    pub fn stamp(&mut self, now: Instant) {
        for revision in &mut self.revisions[self.stamped.max(1)..] {
            revision.time = Some(now);
        }
        self.stamped = self.revisions.len();
    }

    /// The text of revision `id`, built from `text`, the current text. An
    /// open step is undone first on the copy. Return `None` if `id` does
    /// not exist.
    pub fn text_at(&self, id: usize, text: &Rope) -> Option<Rope> {
        if id >= self.revisions.len() {
            return None;
        }
        let mut copy = text.clone();
        let open = self.open.iter().map(|step| &step.changes);
        let (ups, downs) = self.path(self.current, id);
        let up_changes = ups.iter().map(|&n| &self.revisions[n].step.changes);
        for changes in open.chain(up_changes) {
            for (_, inverse) in changes.iter().rev() {
                inverse.apply(&mut copy);
            }
        }
        for &node in &downs {
            for (forward, _) in &self.revisions[node].step.changes {
                forward.apply(&mut copy);
            }
        }
        Some(copy)
    }

    /// The lines of `text` (the text of revision `id`) that the step of
    /// `id` changed, sorted. A delete marks the line of the gap.
    pub fn changed_lines(&self, id: usize, text: &Rope) -> Vec<usize> {
        let Some(revision) = self.revisions.get(id) else {
            return Vec::new();
        };
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (forward, _) in &revision.step.changes {
            for range in &mut ranges {
                let start = forward.map_pos(range.start, Assoc::Before);
                let end = forward.map_pos(range.end, Assoc::Before);
                *range = start..end.max(start);
            }
            ranges.extend(forward.changed_ranges());
        }
        lines_of(text, &ranges)
    }
}

/// The lines of `text` that `ranges` touch, sorted. A range that starts
/// with a line break (`o`, `<CR>` at the end of a line) does not touch the
/// line before the break: that line keeps its text.
fn lines_of(text: &Rope, ranges: &[Range<usize>]) -> Vec<usize> {
    let len = text.len_chars();
    let line = |pos: usize| text.char_to_line(pos.min(len));
    let mut lines: Vec<usize> = ranges
        .iter()
        .flat_map(|r| {
            let break_first = r.end > r.start && text.get_char(r.start) == Some('\n');
            let start = r.start + usize::from(break_first);
            line(start)..=line(r.end.saturating_sub(1).max(start))
        })
        .collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::changeset::ChangeSet;
    use ropey::Rope;

    /// Apply `cs` to `text` and record it in `history`.
    fn edit(history: &mut History, text: &mut Rope, cs: ChangeSet) {
        let inverse = cs.invert(text);
        cs.apply(text);
        history.record(cs, inverse);
    }

    fn one_step(history: &mut History, text: &mut Rope, cs: ChangeSet, after: usize) {
        history.begin_step(&Cursors::single(0));
        edit(history, text, cs);
        history.end_step(&Cursors::single(after));
    }

    /// Append `s` at the end of `text` as one step.
    fn append(history: &mut History, text: &mut Rope, s: &str) {
        let len = text.len_chars();
        one_step(history, text, ChangeSet::insert(len, len, s), len);
    }

    #[test]
    fn undo_redo_single() {
        let mut text = Rope::from_str("abc");
        let mut history = History::default();
        one_step(&mut history, &mut text, ChangeSet::insert(3, 3, "d"), 3);
        assert_eq!(text, "abcd");
        assert_eq!(
            history.undo(&mut text).map(|(c, _)| c.primary().pos),
            Some(0)
        );
        assert_eq!(text, "abc");
        assert_eq!(
            history.redo(&mut text).map(|(c, _)| c.primary().pos),
            Some(3)
        );
        assert_eq!(text, "abcd");
    }

    #[test]
    fn undo_groups_whole_step() {
        let mut text = Rope::from_str("");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        for (i, ch) in ["a", "b", "c"].into_iter().enumerate() {
            edit(&mut history, &mut text, ChangeSet::insert(i, i, ch));
        }
        history.end_step(&Cursors::single(2));
        assert_eq!(text, "abc");
        history.undo(&mut text);
        assert_eq!(text, "");
    }

    #[test]
    fn redo_cleared_after_new_edit() {
        let mut text = Rope::from_str("x");
        let mut history = History::default();
        one_step(&mut history, &mut text, ChangeSet::insert(1, 1, "y"), 1);
        history.undo(&mut text);
        one_step(&mut history, &mut text, ChangeSet::insert(1, 0, "z"), 0);
        assert!(history.redo(&mut text).is_none());
        assert_eq!(text, "zx");
    }

    #[test]
    fn revision_returns_after_undo_and_is_unique() {
        let mut text = Rope::from_str("x");
        let mut history = History::default();
        let start = history.revision();
        one_step(&mut history, &mut text, ChangeSet::insert(1, 1, "y"), 1);
        let first = history.revision();
        assert_ne!(first, start);
        history.undo(&mut text);
        assert_eq!(history.revision(), start);
        one_step(&mut history, &mut text, ChangeSet::insert(1, 1, "z"), 1);
        assert_ne!(
            history.revision(),
            first,
            "a new branch must not reuse a revision"
        );
    }

    #[test]
    fn nested_steps_close_at_the_outermost_end() {
        let mut text = Rope::from_str("");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(0, 0, "a"));
        history.end_step(&Cursors::single(1));
        assert!(history.is_open());
        edit(&mut history, &mut text, ChangeSet::insert(1, 1, "b"));
        history.end_step(&Cursors::single(2));
        assert!(!history.is_open());
        history.undo(&mut text);
        assert_eq!(text, "");
    }

    #[test]
    fn a_session_is_a_flag_not_a_level() {
        let mut text = Rope::from_str("a");
        let mut history = History::default();
        history.begin_session(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(1, 1, "\n"));
        history.begin_session(&Cursors::single(2));
        edit(&mut history, &mut text, ChangeSet::insert(2, 2, "b"));
        history.end_session(&Cursors::single(2));
        assert!(!history.is_open(), "one end_session closes the step");
        one_step(&mut history, &mut text, ChangeSet::delete(3, 2..3), 2);
        history.undo(&mut text);
        assert_eq!(text, "a\nb", "the next change is a step of its own");
        history.undo(&mut text);
        assert_eq!(text, "a");
    }

    #[test]
    fn a_session_keeps_the_step_open_past_end_step() {
        let mut text = Rope::from_str("");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(0, 0, "a"));
        history.begin_session(&Cursors::single(1));
        history.end_step(&Cursors::single(1));
        assert!(history.is_open(), "the session keeps the step open");
        edit(&mut history, &mut text, ChangeSet::insert(1, 1, "b"));
        history.end_session(&Cursors::single(2));
        assert!(!history.is_open());
        history.undo(&mut text);
        assert_eq!(text, "");
    }

    #[test]
    fn a_session_in_a_step_closes_at_the_end_step() {
        let mut text = Rope::from_str("");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        history.begin_session(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(0, 0, "a"));
        history.end_session(&Cursors::single(1));
        assert!(history.is_open(), "the step level is still open");
        edit(&mut history, &mut text, ChangeSet::insert(1, 1, "b"));
        history.end_step(&Cursors::single(2));
        assert!(!history.is_open());
        history.undo(&mut text);
        assert_eq!(text, "");
    }

    #[test]
    fn undo_in_a_session_keeps_the_session() {
        let mut text = Rope::from_str("a");
        let mut history = History::default();
        history.begin_session(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(1, 0, "x"));
        history.undo(&mut text);
        assert!(history.in_session());
        for (i, s) in ["y", "z"].into_iter().enumerate() {
            history.begin_step(&Cursors::single(i));
            edit(&mut history, &mut text, ChangeSet::insert(i + 1, i, s));
            history.end_step(&Cursors::single(i + 1));
        }
        history.end_session(&Cursors::single(2));
        assert_eq!(text, "yza");
        history.undo(&mut text);
        assert_eq!(text, "a", "y and z are one step");
    }

    #[test]
    fn empty_step_is_discarded() {
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        history.end_step(&Cursors::single(0));
        assert_eq!(history.revision(), 0);
        assert!(history.undo(&mut Rope::new()).is_none());
    }

    #[test]
    fn undo_on_empty_history_is_none() {
        let mut history = History::default();
        assert!(history.undo(&mut Rope::new()).is_none());
        assert!(history.redo(&mut Rope::new()).is_none());
    }

    #[test]
    fn undo_closes_an_open_step() {
        let mut text = Rope::from_str("a");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(1, 1, "b"));
        assert_eq!(
            history.undo(&mut text).map(|(c, _)| c.primary().pos),
            Some(0)
        );
        assert_eq!(text, "a");
    }

    #[test]
    fn a_change_after_undo_starts_a_branch() {
        let mut text = Rope::new();
        let mut history = History::default();
        append(&mut history, &mut text, "a");
        append(&mut history, &mut text, "b");
        history.undo(&mut text);
        append(&mut history, &mut text, "c");
        assert_eq!(text, "ac");
        assert_eq!(history.children(1), &[2, 3]);
        assert_eq!(history.revision(), 3);
        history.jump(2, &mut text);
        assert_eq!(text, "ab", "the old branch is still there");
        history.undo(&mut text);
        assert_eq!(text, "a");
        history.redo(&mut text);
        assert_eq!(text, "ab", "redo follows the branch of the last undo");
    }

    #[test]
    fn redo_goes_to_the_newest_child_after_a_change() {
        let mut text = Rope::new();
        let mut history = History::default();
        append(&mut history, &mut text, "a");
        history.undo(&mut text);
        append(&mut history, &mut text, "b");
        history.undo(&mut text);
        history.redo(&mut text);
        assert_eq!(text, "b");
    }

    #[test]
    fn earlier_and_later_walk_by_number_across_branches() {
        let mut text = Rope::new();
        let mut history = History::default();
        append(&mut history, &mut text, "a");
        append(&mut history, &mut text, "b");
        history.undo(&mut text);
        append(&mut history, &mut text, "c");
        let texts: Vec<&str> = vec!["", "a", "ab", "ac"];
        for want in (0..3).rev() {
            history.earlier(1, &mut text);
            assert_eq!(text, texts[want]);
        }
        assert!(history.earlier(1, &mut text).is_none());
        history.later(2, &mut text);
        assert_eq!(text, "ab");
        history.later(5, &mut text);
        assert_eq!(text, "ac");
        assert!(history.later(1, &mut text).is_none());
    }

    #[test]
    fn jump_returns_the_cursors_of_the_last_step() {
        let mut text = Rope::from_str("x");
        let mut history = History::default();
        one_step(&mut history, &mut text, ChangeSet::insert(1, 1, "y"), 7);
        one_step(&mut history, &mut text, ChangeSet::insert(2, 2, "z"), 9);
        let (cursors, applied) = history.jump(0, &mut text).expect("jumps");
        assert_eq!((cursors.primary().pos, applied.len()), (0, 2));
        let (cursors, _) = history.jump(1, &mut text).expect("jumps");
        assert_eq!(cursors.primary().pos, 7);
        assert!(history.jump(1, &mut text).is_none(), "already there");
        assert!(history.jump(9, &mut text).is_none(), "no such revision");
    }

    #[test]
    fn text_at_builds_any_revision_and_changes_nothing() {
        let mut text = Rope::new();
        let mut history = History::default();
        append(&mut history, &mut text, "a");
        append(&mut history, &mut text, "b");
        history.undo(&mut text);
        append(&mut history, &mut text, "c");
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(2, 2, "!"));
        let at = |id| history.text_at(id, &text).map(|r| r.to_string());
        assert_eq!(at(0).as_deref(), Some(""));
        assert_eq!(at(2).as_deref(), Some("ab"));
        assert_eq!(at(3).as_deref(), Some("ac"), "the open step is not in it");
        assert_eq!(at(4), None);
        assert_eq!(text, "ac!");
    }

    #[test]
    fn changed_lines_follow_later_changes_in_the_step() {
        let mut text = Rope::from_str("a\nb\nc\n");
        let mut history = History::default();
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(6, 4, "X"));
        edit(&mut history, &mut text, ChangeSet::insert(7, 0, "new\n"));
        edit(&mut history, &mut text, ChangeSet::delete(11, 6..8));
        history.end_step(&Cursors::single(0));
        assert_eq!(text, "new\na\nXc\n");
        assert_eq!(history.changed_lines(1, &text), vec![0, 2]);
        history.begin_step(&Cursors::single(0));
        edit(&mut history, &mut text, ChangeSet::insert(9, 3, "\n"));
        edit(&mut history, &mut text, ChangeSet::insert(10, 4, "z"));
        history.end_step(&Cursors::single(0));
        assert_eq!(text, "new\nz\na\nXc\n");
        assert_eq!(history.changed_lines(2, &text), vec![1], "o leaves line 0");
        assert_eq!(history.changed_lines(0, &text), Vec::<usize>::new());
    }

    #[test]
    fn stamp_sets_the_time_of_new_revisions_only() {
        let mut text = Rope::new();
        let mut history = History::default();
        let t0 = Instant::now();
        append(&mut history, &mut text, "a");
        history.stamp(t0);
        append(&mut history, &mut text, "b");
        let t1 = t0 + std::time::Duration::from_secs(5);
        history.stamp(t1);
        assert_eq!(history.time(0), None);
        assert_eq!(history.time(1), Some(t0));
        assert_eq!(history.time(2), Some(t1));
    }

    /// A small random generator, so that the property test needs no crate.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(self.0 >> 33).expect("fits") % n.max(1)
        }
    }

    /// Random edits, undos, redos, jumps, `g-` and `g+`. After each
    /// operation, the text must equal the text that was seen at that
    /// revision, and `text_at` must give the text of every revision.
    #[test]
    fn random_walks_keep_every_revision_text() {
        for seed in 0..40 {
            let mut rng = Lcg(seed);
            let mut text = Rope::new();
            let mut history = History::default();
            let mut seen = vec![String::new()];
            for _ in 0..60 {
                random_op(&mut rng, &mut history, &mut text, &mut seen);
                assert_eq!(text.to_string(), seen[history.revision()], "seed {seed}");
            }
            for (id, want) in seen.iter().enumerate() {
                let got = history.text_at(id, &text).map(|r| r.to_string());
                assert_eq!(got.as_deref(), Some(want.as_str()), "seed {seed}");
            }
        }
    }

    fn random_op(rng: &mut Lcg, history: &mut History, text: &mut Rope, seen: &mut Vec<String>) {
        let len = text.len_chars();
        match rng.below(6) {
            0 | 1 => {
                let at = rng.below(len + 1);
                let end = (at + rng.below(3)).min(len);
                let s = ["x", "yz\n", "", "日本"][rng.below(4)];
                if at == end && s.is_empty() {
                    return;
                }
                one_step(history, text, ChangeSet::replace(len, at..end, s), at);
                seen.push(text.to_string());
            }
            2 => drop(history.undo(text)),
            3 => drop(history.redo(text)),
            4 => drop(history.jump(rng.below(seen.len()), text)),
            _ if rng.below(2) == 0 => drop(history.earlier(1 + rng.below(2), text)),
            _ => drop(history.later(1 + rng.below(2), text)),
        }
    }
}
