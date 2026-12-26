//! Fuzzy subsequence matcher with fzf-v1-style boundary bonuses and smartcase.
//!
//! Space-separated terms must all match. A term with any uppercase char is
//! case-sensitive; an all-lowercase term is case-insensitive.

/// Score `candidate` against `pattern`. Return `(score, matched_char_indices)`,
/// or `None` if any space-separated term is not a subsequence of `candidate`.
pub fn score(pattern: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let terms: Vec<&str> = pattern.split_whitespace().collect();
    if terms.is_empty() {
        return Some((0, Vec::new()));
    }
    let mut total = 0i32;
    let mut all_indices = Vec::new();
    for term in terms {
        let (s, idx) = score_term(term, candidate)?;
        total += s;
        all_indices.extend(idx);
    }
    all_indices.sort_unstable();
    all_indices.dedup();
    Some((total, all_indices))
}

/// Score a single whitespace-free term against `candidate`.
fn score_term(term: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let case_sensitive = term.chars().any(char::is_uppercase);
    // Most candidates do not match. Find that out before any allocation, and
    // on bytes if possible: nearly all paths and symbol names are ASCII.
    let first = if term.is_ascii() && candidate.is_ascii() {
        first_hit(term.bytes(), candidate.bytes(), |a, b| {
            a == b || (!case_sensitive && a.eq_ignore_ascii_case(&b))
        })?
    } else {
        first_hit(term.chars(), candidate.chars(), |a, b| {
            char_eq(a, b, case_sensitive)
        })?
    };
    let pat: Vec<char> = term.chars().collect();
    let window = Window::new(candidate, first, case_sensitive);
    let (best, mut indices) = align(&pat, &window)?;
    for i in &mut indices {
        *i += first;
    }
    let len = first + window.chars.len();
    Some((best - i32::try_from(len / 8).unwrap_or(0), indices))
}

/// The index in `cand` of the first char of `pat`, or `None` if `pat` is not
/// a subsequence of `cand`.
fn first_hit<T: Copy>(
    mut pat: impl Iterator<Item = T>,
    cand: impl Iterator<Item = T>,
    eq: impl Fn(T, T) -> bool,
) -> Option<usize> {
    let mut cand = cand.enumerate();
    let mut next_hit = |p| cand.find(|&(_, c)| eq(p, c));
    let (first, _) = next_hit(pat.next()?)?;
    pat.all(|p| next_hit(p).is_some()).then_some(first)
}

/// The candidate from the first char that a match can use.
struct Window {
    chars: Vec<char>,
    /// The boundary bonus of each char.
    bonuses: Vec<i32>,
    case_sensitive: bool,
}

impl Window {
    fn new(candidate: &str, first: usize, case_sensitive: bool) -> Self {
        let mut rest = candidate.chars();
        let mut prev = first.checked_sub(1).and_then(|i| rest.nth(i));
        // `collect` cannot know the size, and grows the vector many times.
        let mut chars = Vec::with_capacity(rest.as_str().len());
        chars.extend(rest);
        let bonuses = chars
            .iter()
            .map(|&c| position_bonus(prev.replace(c), c))
            .collect();
        Self {
            chars,
            bonuses,
            case_sensitive,
        }
    }

    /// The points for `target` on char `j`, or `None` if they are not equal.
    fn points(&self, target: char, j: usize) -> Option<i32> {
        let c = self.chars[j];
        char_eq(target, c, self.case_sensitive)
            .then(|| 16 + self.bonuses[j] + i32::from(target == c))
    }
}

/// The score of a place that no match can use.
const NO_MATCH: i32 = i32::MIN / 4;

/// The best way to put the chars of `pat` on the chars of `window`, in order:
/// the score, and the index for each char of `pat`.
///
/// `row[j]` is the best score of the chars of `pat` so far, if the last one is
/// on char `j`. `prev_pos[i][j]` tells where char `i - 1` is then.
fn align(pat: &[char], window: &Window) -> Option<(i32, Vec<usize>)> {
    let n = window.chars.len();
    let mut prev_pos = vec![vec![0usize; n]; pat.len()];
    let mut row: Vec<i32> = (0..n)
        .map(|j| match window.points(pat[0], j) {
            Some(points) => points - i32::try_from(j).unwrap_or(0),
            None => NO_MATCH,
        })
        .collect();
    for i in 1..pat.len() {
        row = next_row(pat[i], window, &row, &mut prev_pos[i]);
    }
    let (end, &best) = row.iter().enumerate().max_by_key(|&(_, s)| s)?;
    let mut indices = vec![end; pat.len()];
    for i in (1..pat.len()).rev() {
        indices[i - 1] = prev_pos[i][indices[i]];
    }
    Some((best, indices))
}

/// The row for the next char of the pattern, `target`. The char before it is
/// on `j - 1`, or further back: a gap costs 3 points, and 1 more for each
/// char.
fn next_row(target: char, window: &Window, row: &[i32], prev_pos: &mut [usize]) -> Vec<i32> {
    let mut next = vec![NO_MATCH; row.len()];
    let (mut gapped, mut gapped_at) = (NO_MATCH, 0);
    for j in 1..row.len() {
        let adjacent = row[j - 1];
        if adjacent - 3 > gapped {
            (gapped, gapped_at) = (adjacent - 3, j - 1);
        }
        if gapped == NO_MATCH {
            continue;
        }
        gapped -= 1;
        if let Some(points) = window.points(target, j) {
            (next[j], prev_pos[j]) = if adjacent >= gapped {
                (adjacent + points, j - 1)
            } else {
                (gapped + points, gapped_at)
            };
        }
    }
    next
}

/// Boundary bonus for `cur` preceded by `prev`.
fn position_bonus(prev: Option<char>, cur: char) -> i32 {
    match prev {
        None => 16,
        Some('/' | '\\') => 14,
        Some('_' | '-' | '.' | ' ' | ':') => 12,
        Some(p) if p.is_lowercase() && cur.is_uppercase() => 10,
        _ => 0,
    }
}

fn char_eq(a: char, b: char, case_sensitive: bool) -> bool {
    if case_sensitive {
        a == b
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}
