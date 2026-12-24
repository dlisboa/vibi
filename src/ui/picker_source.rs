//! Where a picker gets its items from a background job, and when the job
//! starts and stops.
//!
//! There are two kinds of source:
//!
//! - A listing (the file picker): one job starts when the picker opens.
//!   The query filters its items. A change of the query does not start
//!   it again.
//! - A live search (grep): the query is the search. A change of the
//!   query cancels the running job at once. The new job starts after
//!   `DEBOUNCE` without a change. A query given when the picker opens
//!   (`:grep text`) starts at once.
//!
//! `<C-c>` cancels the job and any search that waits for its time. The
//! items that are shown stay. Only a change of the query starts a new
//! search.
//!
//! The picker gets no clock. The app calls `Component::poll` with the
//! time after each event and from `tick`, so a query change is stamped
//! with the time of the poll that follows the key.

use std::time::{Duration, Instant};

use crate::job::Job;

/// How long a live search waits after the last change of the query.
pub const DEBOUNCE: Duration = Duration::from_millis(150);

/// A search for a live picker: the query in, a job that sends the items.
pub(super) type StartFn<T> = Box<dyn FnMut(&str) -> Job<T>>;

/// When the next search starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Due {
    /// At the next poll.
    Now,
    /// The query changed: `DEBOUNCE` after the next poll.
    Changed,
    /// At this time.
    At(Instant),
}

/// What `Source::poll` did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Polled<T> {
    /// Nothing changed.
    Idle,
    /// A new search started: drop the old items.
    Restarted,
    /// New items arrived.
    Items(Vec<T>),
}

/// The job of a picker and the state of its search.
pub(super) struct Source<T> {
    /// The search of a live picker. A listing has none.
    start: Option<StartFn<T>>,
    job: Option<Job<T>>,
    due: Option<Due>,
}

impl<T> std::fmt::Debug for Source<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source")
            .field("live", &self.start.is_some())
            .field("loading", &self.job.is_some())
            .field("due", &self.due)
            .finish()
    }
}

impl<T> Source<T> {
    /// A listing that runs `job`.
    pub(super) fn listing(job: Job<T>) -> Self {
        Self {
            start: None,
            job: Some(job),
            due: None,
        }
    }

    /// A live search. It runs at the first poll if `query` is not empty.
    pub(super) fn live(start: StartFn<T>, query: &str) -> Self {
        Self {
            start: Some(start),
            job: None,
            due: (!query.is_empty()).then_some(Due::Now),
        }
    }

    /// True for a live search: the query is not a filter.
    pub(super) fn is_live(&self) -> bool {
        self.start.is_some()
    }

    /// True while a job runs.
    pub(super) fn is_loading(&self) -> bool {
        self.job.is_some()
    }

    /// When the next search starts, if one waits for its time.
    pub(super) fn deadline(&self) -> Option<Instant> {
        match self.due {
            Some(Due::At(at)) => Some(at),
            _ => None,
        }
    }

    /// The query of a live search changed: cancel the job and wait for
    /// `DEBOUNCE`.
    pub(super) fn query_changed(&mut self) {
        self.job = None;
        self.due = Some(Due::Changed);
    }

    /// `<C-c>`: cancel the job and the waiting search.
    pub(super) fn stop(&mut self) {
        self.job = None;
        self.due = None;
    }

    /// Start a search that is due at `now`, then take the new items.
    pub(super) fn poll(&mut self, now: Instant, query: &str) -> Polled<T> {
        match self.due {
            Some(Due::Changed) => self.due = Some(Due::At(now + DEBOUNCE)),
            Some(Due::Now) => return self.restart(query),
            Some(Due::At(at)) if now >= at => return self.restart(query),
            _ => {}
        }
        let Some(job) = &self.job else {
            return Polled::Idle;
        };
        let done = job.is_done();
        let items = job.take();
        if done {
            self.job = None;
        }
        if items.is_empty() {
            Polled::Idle
        } else {
            Polled::Items(items)
        }
    }

    fn restart(&mut self, query: &str) -> Polled<T> {
        self.due = None;
        self.job = None;
        if !query.is_empty()
            && let Some(start) = &mut self.start
        {
            self.job = Some(start(query));
        }
        Polled::Restarted
    }
}
