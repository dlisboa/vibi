//! The pending-key state machine: keys in normal mode → one resolved command.
//!
//! A vi command can take several keys: `"a2d3w`. `Pending` receives one
//! key at a time and returns a `Step`: wait for more keys, run a resolved
//! command, or cancel.
//!
//! ```text
//!  Idle ──digit──▶ Count ──"r──▶ Register ──op──▶ OperatorPending ──digit──▶ OpCount
//!   │  ▲                                              │                         │
//!   │  └──────────── Run / Cancel ◀──── motion, same op (dd), f{c} ◀────────────┘
//!   └── motion, command, f{c} ──▶ Run
//! ```
//!
//! Rules (see `docs/vi-grammar.md` §2):
//!
//! - `0` is a digit only after a count has started. Alone, it is a motion.
//! - The counts before and after the operator multiply: `2d3w` deletes 6
//!   words. Counts saturate at `MAX_COUNT`.
//! - The same operator key twice (`dd`, `yy`) is the operator on whole
//!   lines. For a two-key operator, its last key also works: `gUU`, `g~~`.
//! - `<Esc>` cancels any pending keys. An unknown key cancels silently.
//! - A command after an operator cancels: vi has no `d` + `x`.
//! - Surround: `s` in normal mode is the operator `Operator::Surround`.
//!   The resolved command then waits for one more char (`siw)`). In the
//!   operator-pending map, `s` is `Action::Surround` (`Pending::surround`):
//!   `ss` is the surround operator on the line, `ds` waits for one char
//!   (`ds)`), and `cs` waits for two (`cs)]`). After `y`, `s` cancels.
//! - After the surround operator, which-key shows only the text-object
//!   groups `a` and `i` (`Waiting::Objects`). The other motions
//!   (`sw"`, `s$'`) work, but the popup does not show them.

use super::key::{KeyCode, KeyEvent};
use super::keymap::{Action, CharTarget, Keymap, Keymaps, Lookup, Node};
use crate::commands::{Command, Operator, surround};
use crate::core::motion::{CharSearch, Motion};
use crate::core::textobject::TextObject;

/// The largest count. A larger typed count is reduced to this value, so
/// that a command that repeats its work cannot run out of memory.
pub const MAX_COUNT: usize = 999_999;

/// What to do after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The keys so far are a prefix. Wait for the next key.
    Wait,
    /// The keys form a complete command.
    Run(Resolved),
    /// The keys form no command. They are dropped.
    Cancel,
}

/// A complete command, ready to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved {
    /// The count, or `None` if the user typed none.
    pub count: Option<usize>,
    /// The register from `"r`, if any.
    pub register: Option<char>,
    /// The char argument of a `CharTarget::Command`, for example `r{c}`,
    /// or the delimiter of the surround operator.
    pub char_arg: Option<char>,
    /// The second char of a `CharTarget::TwoChars` command.
    pub char_arg2: Option<char>,
    /// What to run.
    pub what: Resolution,
}

/// The kinds of complete commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// A command.
    Command(&'static Command),
    /// A cursor motion.
    Motion(Motion),
    /// An operator with a motion: `dw`.
    OperatorMotion(Operator, Motion),
    /// An operator on whole lines: `dd`.
    OperatorLine(Operator),
    /// An operator with a text object: `diw`.
    OperatorObject(Operator, TextObject, bool),
    /// A text object in visual mode: select it.
    SelectObject(TextObject, bool),
    /// Open the search prompt. The operator, if any, waits for the search.
    Search {
        /// True for `/`.
        forward: bool,
        /// The pending operator, for `d/foo<CR>`.
        operator: Option<Operator>,
    },
}

impl Resolution {
    /// The operator of an operator resolution.
    pub fn operator(self) -> Option<Operator> {
        match self {
            Resolution::OperatorMotion(op, _)
            | Resolution::OperatorLine(op)
            | Resolution::OperatorObject(op, ..) => Some(op),
            _ => None,
        }
    }
}

/// What the pending keys wait for, for the which-key popup.
#[derive(Debug, Clone, Copy)]
pub enum Waiting<'a> {
    /// The next key of a group: its label and node.
    Group(&'static str, &'a Node),
    /// The range of the surround operator: the operator-pending root.
    /// Which-key shows only its text-object groups `a` and `i`.
    Objects(&'a Node),
    /// A register name, after `"`.
    Register,
    /// A mark name, after `'` or `` ` ``.
    Mark,
    /// Another char (`f`, `r` …): nothing to list.
    Char,
}

/// The pending keys of normal mode. See the module doc.
#[derive(Debug, Default)]
pub struct Pending {
    count: Option<usize>,
    register: Option<char>,
    awaiting_register: bool,
    operator: Option<Operator>,
    op_keys: Vec<KeyEvent>,
    op_count: Option<usize>,
    keys: Vec<KeyEvent>,
    awaiting_char: Option<CharTarget>,
    first_char: Option<char>,
    held: Option<Resolution>,
}

impl Pending {
    /// True if no keys are pending.
    pub fn is_idle(&self) -> bool {
        self.count.is_none()
            && self.register.is_none()
            && !self.awaiting_register
            && self.operator.is_none()
            && self.keys.is_empty()
            && self.awaiting_char.is_none()
            && self.held.is_none()
    }

    /// What the pending keys wait for, or `None` when idle.
    pub fn waiting<'a>(&self, maps: &'a Keymaps, visual: bool) -> Option<Waiting<'a>> {
        if self.awaiting_register {
            return Some(Waiting::Register);
        }
        if self.held.is_some() {
            return Some(Waiting::Char);
        }
        if let Some(target) = self.awaiting_char {
            return Some(if matches!(target, CharTarget::Mark { .. }) {
                Waiting::Mark
            } else {
                Waiting::Char
            });
        }
        let map = self.keymap(maps, visual);
        if self.keys.is_empty() {
            return match self.operator? {
                Operator::Surround => Some(Waiting::Objects(map.root())),
                _ => Some(Waiting::Group("motion", map.root())),
            };
        }
        match map.lookup(&self.keys) {
            Lookup::Prefix(node @ Node::Group { label, .. }) => Some(Waiting::Group(label, node)),
            _ => None,
        }
    }

    /// The keymap for the next key. A pending operator uses the
    /// operator-pending map in all modes.
    fn keymap<'a>(&self, maps: &'a Keymaps, visual: bool) -> &'a Keymap {
        match (self.operator.is_some(), visual) {
            (true, _) => &maps.operator_pending,
            (false, true) => &maps.visual,
            (false, false) => &maps.normal,
        }
    }

    /// Handle one key. See the module doc. `visual` selects the visual
    /// keymap instead of the normal keymap.
    pub fn push(&mut self, key: KeyEvent, maps: &Keymaps, visual: bool) -> Step {
        let step = self.step(key, maps, visual);
        if step != Step::Wait {
            *self = Pending::default();
        }
        step
    }

    fn step(&mut self, key: KeyEvent, maps: &Keymaps, visual: bool) -> Step {
        if key.code == KeyCode::Esc && !self.is_idle() {
            return Step::Cancel;
        }
        if let Some(what) = self.held.take() {
            return key
                .plain_char()
                .map_or(Step::Cancel, |c| self.run(what, Some(c)));
        }
        if let Some(target) = self.awaiting_char.take() {
            return key
                .plain_char()
                .map_or(Step::Cancel, |c| self.resolve_char(target, c));
        }
        if self.awaiting_register {
            self.awaiting_register = false;
            self.register = Some(key.plain_char().unwrap_or('"'));
            return Step::Wait;
        }
        if self.keys.is_empty() && self.take_special(key) {
            return Step::Wait;
        }
        self.keys.push(key);
        match self.keymap(maps, visual).lookup(&self.keys) {
            Lookup::Prefix(_) => Step::Wait,
            Lookup::Found(action) => self.resolve_action(*action),
            Lookup::NotFound => self.same_operator_again(&maps.normal),
        }
    }

    /// Handle a digit (count) or `"` (register) at the start of a sequence.
    /// Return true if the key was used.
    fn take_special(&mut self, key: KeyEvent) -> bool {
        let Some(c) = key.plain_char() else {
            return false;
        };
        let count = if self.operator.is_some() {
            &mut self.op_count
        } else {
            &mut self.count
        };
        match (c, c.to_digit(10)) {
            ('0', _) if count.is_none() => false,
            (_, Some(digit)) => {
                let digit = usize::try_from(digit).unwrap_or(0);
                *count = Some(
                    count
                        .unwrap_or(0)
                        .saturating_mul(10)
                        .saturating_add(digit)
                        .min(MAX_COUNT),
                );
                true
            }
            ('"', None) if self.operator.is_none() && self.count.is_none() => {
                self.awaiting_register = true;
                true
            }
            _ => false,
        }
    }

    fn resolve_action(&mut self, action: Action) -> Step {
        match (action, self.operator) {
            (Action::Motion(m), None) => self.run(Resolution::Motion(m), None),
            (Action::Motion(m), Some(op)) => self.run(Resolution::OperatorMotion(op, m), None),
            (Action::Command(c), None) => self.run(Resolution::Command(c), None),
            (Action::Operator(op), None) => {
                self.operator = Some(op);
                self.op_keys = std::mem::take(&mut self.keys);
                Step::Wait
            }
            (Action::TextObject { obj, inner }, Some(op)) => {
                self.run(Resolution::OperatorObject(op, obj, inner), None)
            }
            (Action::TextObject { obj, inner }, None) => {
                self.run(Resolution::SelectObject(obj, inner), None)
            }
            (Action::Search { forward }, operator) => {
                self.run(Resolution::Search { forward, operator }, None)
            }
            (Action::AwaitChar(target), _) => {
                self.awaiting_char = Some(target);
                Step::Wait
            }
            (Action::Surround, Some(op)) => self.surround(op),
            (Action::Surround, None) => {
                self.operator = Some(Operator::Surround);
                self.run(Resolution::OperatorLine(Operator::Surround), None)
            }
            (Action::Command(_) | Action::Operator(_), Some(_)) => Step::Cancel,
        }
    }

    /// `s` after the operator `op`: see the module doc.
    fn surround(&mut self, op: Operator) -> Step {
        self.keys.clear();
        let target = match op {
            Operator::Surround => return self.run(Resolution::OperatorLine(op), None),
            Operator::Delete => CharTarget::Command(&surround::delete_surround),
            Operator::Change => CharTarget::TwoChars(&surround::change_surround),
            _ => return Step::Cancel,
        };
        self.operator = None;
        self.awaiting_char = Some(target);
        Step::Wait
    }

    /// With an operator pending, the keys of the same operator again mean
    /// "this operator on whole lines" (`dd`, `yy`, `cc`).
    fn same_operator_again(&mut self, normal: &Keymap) -> Step {
        let Some(op) = self.operator else {
            return Step::Cancel;
        };
        if self.op_keys.len() > 1 && self.keys.len() == 1 && self.op_keys.last() == self.keys.last()
        {
            return self.run(Resolution::OperatorLine(op), None);
        }
        match normal.lookup(&self.keys) {
            Lookup::Found(Action::Operator(again)) if *again == op && self.keys == self.op_keys => {
                self.run(Resolution::OperatorLine(op), None)
            }
            _ => Step::Cancel,
        }
    }

    fn resolve_char(&mut self, target: CharTarget, c: char) -> Step {
        let motion = match target {
            CharTarget::Find { forward, till } => Motion::FindChar(CharSearch {
                ch: c,
                forward,
                till,
            }),
            CharTarget::Mark { exact } => Motion::Mark { name: c, exact },
            CharTarget::Command(cmd) if self.operator.is_none() => {
                return self.run(Resolution::Command(cmd), Some(c));
            }
            CharTarget::Command(_) => return Step::Cancel,
            CharTarget::TwoChars(_) if self.operator.is_some() => return Step::Cancel,
            CharTarget::TwoChars(cmd) => {
                let Some(first) = self.first_char else {
                    self.first_char = Some(c);
                    self.awaiting_char = Some(target);
                    return Step::Wait;
                };
                return self.run_with(Resolution::Command(cmd), Some(first), Some(c));
            }
        };
        let what = match self.operator {
            Some(op) => Resolution::OperatorMotion(op, motion),
            None => Resolution::Motion(motion),
        };
        self.run(what, None)
    }

    /// Resolve `what`. A surround operator without its char waits for it.
    fn run(&mut self, what: Resolution, char_arg: Option<char>) -> Step {
        if char_arg.is_none() && what.operator() == Some(Operator::Surround) {
            self.held = Some(what);
            return Step::Wait;
        }
        self.run_with(what, char_arg, None)
    }

    fn run_with(&self, what: Resolution, char_arg: Option<char>, char_arg2: Option<char>) -> Step {
        Step::Run(Resolved {
            count: self.total_count(),
            register: self.register,
            char_arg,
            char_arg2,
            what,
        })
    }

    /// The product of the counts before and after the operator.
    fn total_count(&self) -> Option<usize> {
        match (self.count, self.op_count) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(MAX_COUNT)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::motion::{CharSearch, Motion};
    use crate::input::default_keys::default_keymaps;
    use crate::input::notation::parse_keys;

    /// Push all keys of `notation`. Return the last step.
    fn push_all(notation: &str) -> Step {
        let maps = default_keymaps();
        let mut pending = Pending::default();
        let mut step = Step::Wait;
        for key in parse_keys(notation).expect("valid notation") {
            step = pending.push(key, &maps, false);
        }
        step
    }

    fn resolved(notation: &str) -> Resolved {
        match push_all(notation) {
            Step::Run(r) => r,
            other => panic!("{notation:?} gave {other:?}"),
        }
    }

    #[test]
    fn count_then_motion() {
        let r = resolved("3w");
        assert_eq!(r.count, Some(3));
        assert_eq!(r.what, Resolution::Motion(Motion::WordStart { big: false }));
    }

    #[test]
    fn operator_count_multiplies() {
        let r = resolved("2d3w");
        assert_eq!(r.count, Some(6));
        assert_eq!(
            r.what,
            Resolution::OperatorMotion(Operator::Delete, Motion::WordStart { big: false })
        );
    }

    #[test]
    fn doubled_operator_is_linewise() {
        assert_eq!(
            resolved("dd").what,
            Resolution::OperatorLine(Operator::Delete)
        );
        assert_eq!(resolved("3yy").count, Some(3));
    }

    #[test]
    fn zero_is_motion_or_digit() {
        assert_eq!(resolved("0").what, Resolution::Motion(Motion::LineStart));
        let r = resolved("10j");
        assert_eq!(
            (r.count, r.what),
            (Some(10), Resolution::Motion(Motion::Down))
        );
        assert_eq!(
            resolved("d0").what,
            Resolution::OperatorMotion(Operator::Delete, Motion::LineStart)
        );
    }

    #[test]
    fn huge_count_saturates() {
        assert_eq!(resolved("99999999999999999999j").count, Some(MAX_COUNT));
        assert_eq!(resolved("999999d999999w").count, Some(MAX_COUNT));
    }

    #[test]
    fn esc_cancels_pending() {
        assert_eq!(push_all("d<Esc>"), Step::Cancel);
        assert_eq!(push_all("3<Esc>"), Step::Cancel);
        assert_eq!(push_all("g<Esc>"), Step::Cancel);
    }

    #[test]
    fn multi_key_motion_waits_for_prefix() {
        assert_eq!(push_all("g"), Step::Wait);
        assert_eq!(resolved("gg").what, Resolution::Motion(Motion::FileStart));
        assert_eq!(resolved("5gg").count, Some(5));
    }

    #[test]
    fn f_takes_char_arg() {
        assert_eq!(push_all("f"), Step::Wait);
        let search = CharSearch {
            ch: 'x',
            forward: true,
            till: false,
        };
        assert_eq!(
            resolved("fx").what,
            Resolution::Motion(Motion::FindChar(search))
        );
        let till_back = CharSearch {
            ch: ';',
            forward: false,
            till: true,
        };
        assert_eq!(
            resolved("dT;").what,
            Resolution::OperatorMotion(Operator::Delete, Motion::FindChar(till_back))
        );
    }

    #[test]
    fn register_prefix() {
        let r = resolved("\"a2yy");
        assert_eq!((r.register, r.count), (Some('a'), Some(2)));
    }

    #[test]
    fn unknown_key_cancels_silently() {
        assert_eq!(push_all("Q"), Step::Cancel);
        assert_eq!(push_all("gQ"), Step::Cancel);
        assert_eq!(push_all("dQ"), Step::Cancel);
    }

    #[test]
    fn machine_resets_after_each_command() {
        let maps = default_keymaps();
        let mut pending = Pending::default();
        for key in parse_keys("3dw").expect("ok") {
            pending.push(key, &maps, false);
        }
        assert!(pending.is_idle());
        let step = pending.push(parse_keys("w").expect("ok")[0], &maps, false);
        assert!(matches!(step, Step::Run(Resolved { count: None, .. })));
    }

    #[test]
    fn surround_keys() {
        assert_eq!(push_all("siw"), Step::Wait);
        let r = resolved("siw)");
        assert_eq!(r.char_arg, Some(')'));
        assert_eq!(r.what.operator(), Some(Operator::Surround));
        assert_eq!(
            resolved("ss\"").what,
            Resolution::OperatorLine(Operator::Surround)
        );
        let r = resolved("cs)]");
        assert_eq!((r.char_arg, r.char_arg2), (Some(')'), Some(']')));
        assert_eq!(resolved("ds'").char_arg, Some('\''));
        assert_eq!(push_all("s<Esc>"), Step::Cancel);
    }

    #[test]
    fn ys_cancels() {
        assert_eq!(push_all("ys"), Step::Cancel);
    }

    #[test]
    fn surround_waits_for_an_object_group() {
        let maps = default_keymaps();
        let mut pending = Pending::default();
        pending.push(parse_keys("s").expect("ok")[0], &maps, false);
        assert!(matches!(
            pending.waiting(&maps, false),
            Some(Waiting::Objects(_))
        ));
    }
}
