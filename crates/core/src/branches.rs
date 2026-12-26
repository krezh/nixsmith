/// Whether pushes to a branch are built. Without patterns, only those to the default branch.
pub fn is_branch_wanted(patterns: Option<&[String]>, default_branch: &str, branch: &str) -> bool {
    match patterns {
        Some(patterns) => patterns.iter().any(|pattern| matches(pattern, branch)),
        None => branch == default_branch,
    }
}

/// `*` stands for any text, also with slashes.
fn matches(pattern: &str, text: &str) -> bool {
    let Some((start, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut text) = text.strip_prefix(start) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let end = parts.pop().unwrap_or_default();
    for part in parts {
        // The earliest place leaves the most for the rest.
        let Some((_, after)) = text.split_once(part) else {
            return false;
        };
        text = after;
    }
    text.ends_with(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_stands_for_any_text() {
        for (pattern, branch, expected) in [
            ("main", "main", true),
            ("main", "main2", false),
            ("*", "feature/x", true),
            ("release-*", "release-1.0", true),
            ("release-*", "my-release-1.0", false),
            ("*-stable", "a-stable", true),
            ("*-stable", "a-stable-2", false),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-c-b", false),
            ("ab*bc", "abc", false),
        ] {
            assert_eq!(matches(pattern, branch), expected, "{pattern} {branch}");
        }
    }

    #[test]
    fn the_default_branch_counts_only_without_patterns() {
        assert!(is_branch_wanted(None, "main", "main"));
        assert!(!is_branch_wanted(None, "main", "other"));
        assert!(!is_branch_wanted(Some(&["other".into()]), "main", "main"));
    }
}
