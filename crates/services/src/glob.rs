//! Patterns for branches.

/// GitLab and Bitbucket Cloud: `*` stands for any characters, slashes too, and everything else for itself.
/// (docs.gitlab.com/user/project/repository/branches/protected, developer.atlassian.com/cloud/bitbucket/rest/api-group-branch-restrictions)
pub(crate) fn simple(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(rest) = parts.next().and_then(|first| name.strip_prefix(first)) else { return false };
    let Some(last) = parts.next_back() else { return rest.is_empty() };
    let mut rest = rest;
    for part in parts {
        let Some(at) = rest.find(part) else { return false };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// Data Center: `?` one character, `*` any but slashes, `**` any folders; the pattern has to fit an end of the full name.
/// (confluence.atlassian.com/bitbucketserver/branch-permission-patterns-776639814.html)
pub(crate) fn of_paths(pattern: &str, branch: &str) -> bool {
    let pattern = pattern.trim_start_matches('/');
    let pattern = if pattern.ends_with('/') { format!("{pattern}**") } else { pattern.to_owned() };
    let pattern: Vec<&str> = pattern.split('/').collect();
    let full = format!("refs/heads/{branch}");
    let parts: Vec<&str> = full.split('/').collect();
    // Each pattern and name is short, but a stranger wrote them: the table keeps this at their lengths multiplied.
    (0..parts.len()).any(|start| fits(&pattern, &parts[start..], |part| *part == "**", |pattern, part| fits_part(pattern, part)))
}

fn fits_part(pattern: &str, part: &str) -> bool {
    let (pattern, part): (Vec<char>, Vec<char>) = (pattern.chars().collect(), part.chars().collect());
    fits(&pattern, &part, |c| *c == '*', |pattern, c| *pattern == '?' || pattern == c)
}

/// Whether a pattern fits all of it, where some of its elements stand for any number of elements.
fn fits<P, T>(pattern: &[P], all: &[T], is_any: impl Fn(&P) -> bool, is_one: impl Fn(&P, &T) -> bool) -> bool {
    // `reach[n]`: the pattern so far fits the first n elements.
    let mut reach = vec![false; all.len() + 1];
    reach[0] = true;
    for element in pattern {
        if is_any(element) {
            for at in 1..reach.len() {
                reach[at] |= reach[at - 1];
            }
        } else {
            for at in (1..reach.len()).rev() {
                reach[at] = reach[at - 1] && is_one(element, &all[at - 1]);
            }
            reach[0] = false;
        }
    }
    reach[all.len()]
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_star_is_anything() {
        for (pattern, name, wanted) in [
            // The documentation's own.
            ("foo*", "foo", true),
            ("foo*", "foobar", true),
            ("foo*", "barfoo", false),
            ("*", "main", true),
            ("*-stable", "production/app-stable", true),
            ("main", "main", true),
            ("main", "main2", false),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-c-b", false),
            ("ab*ba", "aba", false),
            ("", "main", false),
            ("**", "main", true),
        ] {
            assert_eq!(simple(pattern, name), wanted, "{pattern} {name}");
        }
    }

    #[test]
    fn paths_fit_from_the_end() {
        for (pattern, name, wanted) in [
            ("main", "main", true),
            ("main", "old/main", true),
            ("main", "main2", false),
            ("stable/*", "stable/1.1", true),
            ("stable/*", "stable/1/1", false),
            ("stable/**", "stable/1/1", true),
            ("foo/", "foo/a/b", true),
            ("heads/**/main", "a/b/main", true),
            ("heads/**/main", "main", true),
            ("refs/tags/*", "main", false),
            ("PROJECT-*", "PROJECT-1234", true),
            ("ma?n", "main", true),
            ("ma?n", "man", false),
            ("**", "anything/at/all", true),
        ] {
            assert_eq!(of_paths(pattern, name), wanted, "{pattern} {name}");
        }
    }

    proptest! {
        #[test]
        fn every_name_fits_itself(name in "[a-z]{1,8}(/[a-z.]{1,8}){0,3}") {
            prop_assert!(simple(&name, &name));
            prop_assert!(of_paths(&name, &name));
        }

        #[test]
        fn nothing_makes_it_fall(pattern in "[*?/aé]{0,40}", name in "[/aé]{0,40}") {
            let _ = simple(&pattern, &name);
            let _ = of_paths(&pattern, &name);
        }
    }
}
