//! The matches of a picker: all items that match the query, and the best
//! `MAX_ROWS` of them, which are the rows that the picker draws.
//!
//! The list of all matches is only indices. The narrowing filter (one
//! more char typed) scores these indices again, so a match that is not in
//! the best rows is not lost. Only the best rows keep the score and the
//! matched char positions. A batch of new items is scored alone and
//! merged into the best rows: the old items are not scored again.

use std::cmp::Ordering;

use super::picker::PickerItem;
use crate::fuzzy::score;

/// The most rows that a picker keeps and draws.
pub const MAX_ROWS: usize = 200;

/// One row of the list.
#[derive(Debug)]
pub(super) struct Row {
    /// The index of the item.
    pub(super) item: usize,
    score: i32,
    /// The char indices in the text of the item that match, sorted.
    pub(super) hits: Vec<usize>,
}

/// The matches of the query, and the best rows.
#[derive(Debug, Default)]
pub(super) struct Matches {
    /// The indices of all matching items, in item order.
    all: Vec<usize>,
    /// The best rows, best first. Equal scores keep the item order.
    top: Vec<Row>,
}

impl Matches {
    /// Score all `items` against `query`. An empty query matches all.
    pub(super) fn new<T: PickerItem>(items: &[T], query: &str) -> Self {
        let mut matches = Self::default();
        matches.add(items, query, 0..items.len());
        matches
    }

    /// Score again only the current matches, for a query that extends
    /// the last one.
    pub(super) fn narrow<T: PickerItem>(&self, items: &[T], query: &str) -> Self {
        let mut matches = Self::default();
        matches.add(items, query, self.all.iter().copied());
        matches
    }

    /// The best rows, best first.
    pub(super) fn rows(&self) -> &[Row] {
        &self.top
    }

    /// The number of matching items.
    pub(super) fn count(&self) -> usize {
        self.all.len()
    }

    /// Score the items at `indices` and merge them into the matches.
    pub(super) fn add<T: PickerItem>(
        &mut self,
        items: &[T],
        query: &str,
        indices: impl Iterator<Item = usize>,
    ) {
        if query.split_whitespace().next().is_none() {
            let start = self.all.len();
            self.all.extend(indices);
            let room = MAX_ROWS.saturating_sub(self.top.len());
            let new = self.all[start..].iter().take(room);
            self.top.extend(new.map(|&item| Row {
                item,
                score: 0,
                hits: Vec::new(),
            }));
            return;
        }
        let scored: Vec<Row> = indices
            .filter_map(|item| {
                let (score, hits) = score(query, &items[item].text())?;
                Some(Row { item, score, hits })
            })
            .collect();
        self.all.extend(scored.iter().map(|row| row.item));
        self.top.extend(scored);
        keep_best(&mut self.top);
    }
}

/// Best first: the higher score, then the lower index.
fn better(a: &Row, b: &Row) -> Ordering {
    b.score.cmp(&a.score).then_with(|| a.item.cmp(&b.item))
}

/// Keep the best `MAX_ROWS` rows of `rows`, sorted.
fn keep_best(rows: &mut Vec<Row>) {
    if rows.len() > MAX_ROWS {
        rows.select_nth_unstable_by(MAX_ROWS, better);
        rows.truncate(MAX_ROWS);
    }
    rows.sort_by(better);
}
