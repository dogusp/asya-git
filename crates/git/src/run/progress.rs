//! The lines in which git says how far it is. `LC_MESSAGES=C` keeps their words; the forms are those of `progress.c` and `sequencer.c` of Git and of Git LFS.

use asya_for_git_model::{Progress, Stage};

/// Reads one line. None if it says something else.
pub(crate) fn parse(line: &[u8]) -> Option<Progress> {
    let line = std::str::from_utf8(line).ok()?;
    let line = line.strip_prefix("remote: ").unwrap_or(line);
    // Behind lines from the remote git clears what stood there before.
    let line = line.strip_suffix("\u{1b}[K").unwrap_or(line).trim();
    if let Some(steps) = line.strip_prefix("Rebasing (") {
        let count = pair(steps.split_once(')')?.0)?;
        return Some(Progress { stage: Stage::Replaying, count: Some(count), bytes: None });
    }
    let (title, rest) = line.split_once(": ")?;
    let known = stage(title);
    let mut parts = rest.trim_start().split(", ");
    let first = parts.next()?;
    let count = if let Some((percent, count)) = first.split_once("% (") {
        percent.trim_start().parse::<u8>().ok()?;
        Some(pair(count.strip_suffix(')')?)?)
    } else {
        // Only a count, as nobody knows the end: `Enumerating objects: 5, done.`
        known?;
        first.parse::<u64>().ok()?;
        None
    };
    Some(Progress { stage: known.unwrap_or(Stage::Working), count, bytes: parts.find_map(size) })
}

fn stage(title: &str) -> Option<Stage> {
    Some(match title {
        "Enumerating objects" | "Counting objects" => Stage::Counting,
        "Compressing objects" => Stage::Compressing,
        "Receiving objects" | "Unpacking objects" => Stage::Receiving,
        "Writing objects" => Stage::Sending,
        "Resolving deltas" | "Checking connectivity" => Stage::Resolving,
        "Updating files" | "Checking out files" => Stage::CheckingOut,
        "Filtering content" | "Downloading LFS objects" | "Uploading LFS objects" => Stage::LargeFiles,
        _ => return None,
    })
}

/// `3/10`
fn pair(text: &str) -> Option<(u64, u64)> {
    let (done, all) = text.split_once('/')?;
    Some((done.parse().ok()?, all.parse().ok()?))
}

/// `1.20 MiB | 2.40 MiB/s`: what stands before the speed.
fn size(text: &str) -> Option<u64> {
    let (number, unit) = text.split(" | ").next()?.trim().split_once(' ')?;
    let unit: u64 = match unit {
        "bytes" | "B" => 1,
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        "KB" => 1_000,
        "MB" => 1_000_000,
        "GB" => 1_000_000_000,
        _ => return None,
    };
    let (whole, part) = number.split_once('.').unwrap_or((number, "0"));
    let whole = whole.parse::<u64>().ok()?.checked_mul(unit)?;
    let tenths = 10_u64.checked_pow(u32::try_from(part.len()).ok()?)?;
    whole.checked_add(part.parse::<u64>().ok()?.checked_mul(unit)? / tenths)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[allow(clippy::unnecessary_wraps, reason = "it is what `parse` gives")]
    fn step(stage: Stage, count: Option<(u64, u64)>, bytes: Option<u64>) -> Option<Progress> {
        Some(Progress { stage, count, bytes })
    }

    #[test]
    fn lines_of_git_are_read() {
        for (line, wanted) in [
            ("remote: Enumerating objects: 5, done.", step(Stage::Counting, None, None)),
            ("remote: Counting objects: 100% (3/3), done.\u{1b}[K", step(Stage::Counting, Some((3, 3)), None)),
            ("remote: Compressing objects:  50% (1/2)        ", step(Stage::Compressing, Some((1, 2)), None)),
            ("Receiving objects:  45% (450/1000), 1.50 MiB | 2.40 MiB/s", step(Stage::Receiving, Some((450, 1000)), Some(1_572_864))),
            ("Receiving objects: 100% (9/9), 512 bytes | 512.00 KiB/s, done.", step(Stage::Receiving, Some((9, 9)), Some(512))),
            ("Writing objects: 100% (3/3), 1.00 KiB | 1.00 KiB/s, done.", step(Stage::Sending, Some((3, 3)), Some(1024))),
            ("Resolving deltas:  10% (1/10)", step(Stage::Resolving, Some((1, 10)), None)),
            ("Updating files:   0% (1/2000)", step(Stage::CheckingOut, Some((1, 2000)), None)),
            ("Filtering content:  50% (1/2), 3.00 MiB | 1.00 MiB/s", step(Stage::LargeFiles, Some((1, 2)), Some(3 << 20))),
            ("Downloading LFS objects:  50% (1/2), 3.2 MB | 1 MB/s", step(Stage::LargeFiles, Some((1, 2)), Some(3_200_000))),
            ("Rebasing (2/5)", step(Stage::Replaying, Some((2, 5)), None)),
            ("Something new:  50% (1/2)", step(Stage::Working, Some((1, 2)), None)),
        ] {
            assert_eq!(parse(line.as_bytes()), wanted, "{line}");
        }
    }

    #[test]
    fn other_lines_are_left() {
        for line in [
            "",
            "Cloning into 'a'...",
            "remote: Total 3 (delta 0), reused 0 (delta 0), pack-reused 0",
            "error: 5",
            "fatal: 50% (1/2",
            "hint: 50% sure",
            "Rebasing (x/5)",
            "Receiving objects: 45% (99999999999999999999/1)",
        ] {
            assert_eq!(parse(line.as_bytes()), None, "{line}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(line in "(remote: )?[A-Z][a-z ]{0,9}: *[0-9]{0,22}%? ?\\(?[0-9]{0,22}/?[0-9]{0,22}\\)?(, [0-9.]{0,30} [KMG]iB)?", bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let _ = (parse(line.as_bytes()), parse(&bytes));
        }
    }
}
