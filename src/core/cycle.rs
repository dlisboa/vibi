//! One step in a list whose first item comes after its last item.

/// The index after `at` in a list of `len` items, or the index before it
/// if not `forward`. An empty list gives `at` back.
pub fn step(at: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return at;
    }
    if forward {
        (at + 1) % len
    } else {
        (at + len - 1) % len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_wraps_around_at_both_ends() {
        assert_eq!(step(0, 3, true), 1);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(2, 3, false), 1);
        assert_eq!(step(0, 3, false), 2);
    }

    #[test]
    fn a_step_in_an_empty_list_does_nothing() {
        assert_eq!(step(0, 0, true), 0);
        assert_eq!(step(0, 0, false), 0);
    }
}
