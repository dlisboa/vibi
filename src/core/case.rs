//! Case changes for `gu`, `gU`, `g~` and visual `u`, `U`, `~`.

/// What a case change does to each char.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// Change to lower case.
    Lower,
    /// Change to upper case.
    Upper,
    /// Swap the case.
    Toggle,
}

/// Change the case of `s`. A char whose case change has more than one char
/// (for example `ß` to `SS`) stays the same, so the length in chars does not
/// change.
pub fn change_case(s: &str, case: Case) -> String {
    let change = |c: char| {
        let changed = match case {
            Case::Upper => only_char(c.to_uppercase()),
            Case::Toggle if c.is_lowercase() => only_char(c.to_uppercase()),
            Case::Lower | Case::Toggle => only_char(c.to_lowercase()),
        };
        changed.unwrap_or(c)
    };
    s.chars().map(change).collect()
}

/// The char of `chars`, or `None` if there is more than one.
fn only_char(mut chars: impl Iterator<Item = char>) -> Option<char> {
    let first = chars.next();
    first.filter(|_| chars.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lower_upper_toggle() {
        assert_eq!(change_case("aBc É", Case::Lower), "abc é");
        assert_eq!(change_case("aBc é", Case::Upper), "ABC É");
        assert_eq!(change_case("aBc", Case::Toggle), "AbC");
        assert_eq!(change_case("ß", Case::Upper), "ß");
    }
}
