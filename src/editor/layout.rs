//! The window layout: a tree of splits.
//!
//! ```text
//! :sp then :vsp                    the tree
//! ┌──────────┬──────────┐          Split(Horizontal)
//! │ view 3   │ view 2   │          ├─ Split(Vertical)
//! ├──────────┴──────────┤          │  ├─ Leaf(3)
//! │ view 1              │          │  └─ Leaf(2)
//! └─────────────────────┘          └─ Leaf(1)
//! ```
//!
//! `Horizontal` stacks its children (`:sp`); `Vertical` puts them side by
//! side (`:vsp`), with a one-column separator between them. Each child has
//! a weight; `areas` shares the space in proportion to the weights. A
//! window is never smaller than `MIN_H` rows or `MIN_W` columns, as long as
//! the screen has the room.

use crate::core::rect::Rect;

use super::view::ViewId;

/// The fewest rows a window gets: one text row and its status line.
pub const MIN_H: u16 = 2;
/// The fewest columns a window gets.
pub const MIN_W: u16 = 1;

/// The direction of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Children are stacked, top to bottom (`:sp`).
    Horizontal,
    /// Children are side by side, left to right (`:vsp`).
    Vertical,
}

/// A direction for `<C-w>h j k l`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// `h`
    Left,
    /// `j`
    Down,
    /// `k`
    Up,
    /// `l`
    Right,
}

/// A node of the layout tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Layout {
    /// One window.
    Leaf(ViewId),
    /// Several children, with their weights.
    Split {
        /// The direction.
        dir: Dir,
        /// The children and their weights.
        children: Vec<(Layout, f32)>,
    },
}

impl Layout {
    /// The views, in order: top to bottom, left to right.
    pub fn views(&self) -> Vec<ViewId> {
        match self {
            Layout::Leaf(id) => vec![*id],
            Layout::Split { children, .. } => {
                children.iter().flat_map(|(c, _)| c.views()).collect()
            }
        }
    }

    /// Split the window `target` in `dir`, and put `new` after it (below
    /// or to the right). If the parent already splits in `dir`, `new`
    /// joins it and takes half of `target`'s weight.
    pub fn split(&mut self, target: ViewId, dir: Dir, new: ViewId) {
        if let Layout::Split { dir: d, children } = self
            && *d == dir
            && let Some(i) = children
                .iter()
                .position(|(c, _)| *c == Layout::Leaf(target))
        {
            let half = children[i].1 / 2.0;
            children[i].1 = half;
            children.insert(i + 1, (Layout::Leaf(new), half));
            return;
        }
        match self {
            Layout::Leaf(id) if *id == target => {
                *self = Layout::Split {
                    dir,
                    children: vec![(Layout::Leaf(target), 1.0), (Layout::Leaf(new), 1.0)],
                };
            }
            Layout::Leaf(_) => {}
            Layout::Split { children, .. } => {
                for (child, _) in children {
                    child.split(target, dir, new);
                }
            }
        }
    }

    /// Exchange the places of the windows `a` and `b`. Each place keeps
    /// its size.
    pub fn swap(&mut self, a: ViewId, b: ViewId) {
        match self {
            Layout::Leaf(id) if *id == a => *id = b,
            Layout::Leaf(id) if *id == b => *id = a,
            Layout::Leaf(_) => {}
            Layout::Split { children, .. } => {
                for (child, _) in children {
                    child.swap(a, b);
                }
            }
        }
    }

    /// Remove the window `id`. A split with one child left becomes that
    /// child.
    pub fn remove(&mut self, id: ViewId) {
        if let Layout::Split { children, .. } = self {
            children.retain(|(c, _)| *c != Layout::Leaf(id));
            for (child, _) in children.iter_mut() {
                child.remove(id);
            }
            if children.len() == 1 {
                let (only, _) = children.remove(0);
                *self = only;
            }
        }
    }

    /// Set all weights to 1 (`<C-w>=`).
    pub fn equalize(&mut self) {
        if let Layout::Split { children, .. } = self {
            for (child, weight) in children {
                *weight = 1.0;
                child.equalize();
            }
        }
    }

    /// The area of each window in `area`, in `views` order.
    pub fn areas(&self, area: Rect) -> Vec<(ViewId, Rect)> {
        let mut out = Vec::new();
        self.collect_areas(area, &mut out, &mut Vec::new());
        out
    }

    /// The one-column separators between side-by-side windows.
    pub fn separators(&self, area: Rect) -> Vec<Rect> {
        let mut out = Vec::new();
        self.collect_areas(area, &mut Vec::new(), &mut out);
        out
    }

    fn collect_areas(
        &self,
        area: Rect,
        views: &mut Vec<(ViewId, Rect)>,
        separators: &mut Vec<Rect>,
    ) {
        match self {
            Layout::Leaf(id) => views.push((*id, area)),
            Layout::Split { dir, children } => {
                for (rect, (child, _)) in
                    child_rects(*dir, children, area).into_iter().zip(children)
                {
                    if *dir == Dir::Vertical && rect.right() < area.right() {
                        separators.push(Rect::new(rect.right(), area.y, 1, area.h));
                    }
                    child.collect_areas(rect, views, separators);
                }
            }
        }
    }

    /// The window next to `from` on `side`. `at` is the screen cell of the
    /// cursor in `from`: among several windows on that side, the one that
    /// covers the cursor's row (or column) wins.
    pub fn neighbor(&self, area: Rect, from: ViewId, side: Side, at: (u16, u16)) -> Option<ViewId> {
        let areas = self.areas(area);
        let (_, r) = *areas.iter().find(|(id, _)| *id == from)?;
        let touching = |c: &Rect| match side {
            Side::Left => c.right() + 1 == r.x || c.right() == r.x,
            Side::Right => r.right() + 1 == c.x || r.right() == c.x,
            Side::Up => c.bottom() == r.y,
            Side::Down => r.bottom() == c.y,
        };
        let overlap = |c: &Rect| match side {
            Side::Left | Side::Right => c.y < r.bottom() && r.y < c.bottom(),
            Side::Up | Side::Down => c.x < r.right() && r.x < c.right(),
        };
        let covers = |c: &Rect| match side {
            Side::Left | Side::Right => (c.y..c.bottom()).contains(&at.1),
            Side::Up | Side::Down => (c.x..c.right()).contains(&at.0),
        };
        let candidates: Vec<&(ViewId, Rect)> = areas
            .iter()
            .filter(|(id, c)| *id != from && touching(c) && overlap(c))
            .collect();
        candidates
            .iter()
            .find(|(_, c)| covers(c))
            .or(candidates.first())
            .map(|(id, _)| *id)
    }

    /// Change the size of window `id` by `delta` cells, along `dir` (rows
    /// for `Horizontal`, columns for `Vertical`), inside `area`. The nearest
    /// split in `dir` that holds the window changes; the other children
    /// share the rest in proportion to their sizes.
    pub fn resize(&mut self, id: ViewId, dir: Dir, delta: i32, area: Rect) {
        self.resize_in(id, dir, delta, area);
    }

    fn resize_in(&mut self, id: ViewId, dir: Dir, delta: i32, area: Rect) -> bool {
        let Layout::Split { dir: d, children } = self else {
            return false;
        };
        let rects = child_rects(*d, children, area);
        let Some(i) = children.iter().position(|(c, _)| c.views().contains(&id)) else {
            return false;
        };
        if children[i].0.resize_in(id, dir, delta, rects[i]) {
            return true;
        }
        if *d != dir {
            return false;
        }
        let sizes: Vec<i32> = rects
            .iter()
            .map(|r| i32::from(if dir == Dir::Horizontal { r.h } else { r.w }))
            .collect();
        let min = i32::from(if dir == Dir::Horizontal { MIN_H } else { MIN_W });
        let total: i32 = sizes.iter().sum();
        let others = i32::try_from(sizes.len() - 1).unwrap_or(0);
        let new = (sizes[i] + delta).clamp(min, (total - others * min).max(min));
        share(children, &sizes, i, new, total, min);
        true
    }

    /// Move window `id` to an edge of the whole layout (`<C-w>H J K L`).
    pub fn move_to_edge(&mut self, id: ViewId, side: Side) {
        if self.views().len() < 2 {
            return;
        }
        self.remove(id);
        let dir = if matches!(side, Side::Left | Side::Right) {
            Dir::Vertical
        } else {
            Dir::Horizontal
        };
        let old = std::mem::replace(self, Layout::Leaf(id));
        let leaf = (Layout::Leaf(id), 1.0);
        let rest = (old, 1.0);
        let children = if matches!(side, Side::Left | Side::Up) {
            vec![leaf, rest]
        } else {
            vec![rest, leaf]
        };
        *self = Layout::Split { dir, children };
    }
}

/// Give child `i` the size `new` and the other children the rest, in
/// proportion to their old sizes, each at least `min`.
fn share(children: &mut [(Layout, f32)], sizes: &[i32], i: usize, new: i32, total: i32, min: i32) {
    let rest_old: i32 = sizes
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(_, s)| *s)
        .sum();
    let rest_new = total - new;
    for (j, (_, weight)) in children.iter_mut().enumerate() {
        let size = if j == i {
            new
        } else if rest_old > 0 {
            (sizes[j] * rest_new / rest_old).max(min)
        } else {
            min
        };
        *weight = f32_from(size.max(1));
    }
}

#[expect(clippy::cast_precision_loss, reason = "sizes are small integers")]
fn f32_from(n: i32) -> f32 {
    n as f32
}

/// The rects of the children of a split in `area`. Vertical splits keep
/// one column for each separator. Each child gets its share of the space
/// by weight (rounded down), the last child gets the rest, and a child is
/// at least the minimum size while the space allows.
fn child_rects(dir: Dir, children: &[(Layout, f32)], area: Rect) -> Vec<Rect> {
    let n = u16::try_from(children.len()).unwrap_or(u16::MAX).max(1);
    let weights: Vec<f32> = children.iter().map(|(_, w)| *w).collect();
    let (total, min) = match dir {
        Dir::Horizontal => (area.h, MIN_H),
        Dir::Vertical => (area.w.saturating_sub(n - 1), MIN_W),
    };
    let (mut at, end, gap) = match dir {
        Dir::Horizontal => (area.y, area.bottom(), 0),
        Dir::Vertical => (area.x, area.right(), 1),
    };
    share_space(&weights, total, min)
        .into_iter()
        .map(|size| {
            at = at.min(end);
            let rect = match dir {
                Dir::Horizontal => Rect::new(area.x, at, area.w, size),
                Dir::Vertical => Rect::new(at, area.y, size, area.h),
            };
            at = at.saturating_add(size).saturating_add(gap);
            rect
        })
        .collect()
}

/// Split `total` cells by `weights`. See `child_rects`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the result is between 0 and total"
)]
fn share_space(weights: &[f32], total: u16, min: u16) -> Vec<u16> {
    let sum: f32 = weights.iter().sum::<f32>().max(f32::EPSILON);
    let n = weights.len();
    let mut sizes: Vec<u16> = weights
        .iter()
        .map(|w| ((f32::from(total) * w / sum).floor() as u16).max(min))
        .collect();
    sizes[n - 1] = total.saturating_sub(sum_of(&sizes[..n - 1]));
    shrink(&mut sizes, total, min);
    shrink(&mut sizes, total, 0);
    sizes
}

/// Take cells from `sizes`, the last one first, until the sum is `total` or
/// less. No size goes below `floor`.
fn shrink(sizes: &mut [u16], total: u16, floor: u16) {
    let mut excess = sum_of(sizes).saturating_sub(total);
    for size in sizes.iter_mut().rev() {
        let give = excess.min(size.saturating_sub(floor));
        *size -= give;
        excess -= give;
    }
}

fn sum_of(sizes: &[u16]) -> u16 {
    sizes.iter().fold(0, |sum, size| sum.saturating_add(*size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_areas() {
        let mut l = Layout::Leaf(ViewId(1));
        l.split(ViewId(1), Dir::Horizontal, ViewId(2));
        l.split(ViewId(2), Dir::Vertical, ViewId(3));
        let areas = l.areas(Rect::new(0, 0, 80, 23));
        assert_eq!(
            areas,
            vec![
                (ViewId(1), Rect::new(0, 0, 80, 11)),
                (ViewId(2), Rect::new(0, 11, 39, 12)),
                (ViewId(3), Rect::new(40, 11, 40, 12)),
            ]
        );
        assert_eq!(
            l.separators(Rect::new(0, 0, 80, 23)),
            vec![Rect::new(39, 11, 1, 12)]
        );
    }

    #[test]
    fn remove_collapses() {
        let mut l = Layout::Leaf(ViewId(1));
        l.split(ViewId(1), Dir::Vertical, ViewId(2));
        l.remove(ViewId(2));
        assert_eq!(l, Layout::Leaf(ViewId(1)));
    }

    #[test]
    fn same_direction_joins_parent() {
        let mut l = Layout::Leaf(ViewId(1));
        l.split(ViewId(1), Dir::Horizontal, ViewId(2));
        l.split(ViewId(2), Dir::Horizontal, ViewId(3));
        assert!(matches!(&l, Layout::Split { children, .. } if children.len() == 3));
    }

    #[test]
    fn tiny_area_never_panics() {
        let mut l = Layout::Leaf(ViewId(1));
        for i in 2..8 {
            l.split(
                ViewId(i - 1),
                if i % 2 == 0 {
                    Dir::Vertical
                } else {
                    Dir::Horizontal
                },
                ViewId(i),
            );
        }
        for (w, h) in [(0, 0), (1, 1), (3, 2), (5, 9)] {
            let areas = l.areas(Rect::new(0, 0, w, h));
            assert!(
                areas.iter().all(|(_, r)| r.right() <= w && r.bottom() <= h),
                "{w}x{h}: {areas:?}"
            );
        }
    }
}
