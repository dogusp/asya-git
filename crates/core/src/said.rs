//! The last lines that the hooks of a command have written, for the commit box. A hook can write for ever, so only its end is kept.

use std::collections::VecDeque;

/// So many lines are kept.
const MOST: usize = 200;
/// So many characters of a line.
const WIDEST: usize = 500;

/// What was said, the oldest line first.
#[derive(Debug, Default)]
pub(crate) struct Said {
    kept: VecDeque<String>,
    /// How many lines went before these.
    gone: usize,
}

impl Said {
    pub(crate) fn add(&mut self, mut line: String) {
        if let Some((end, _)) = line.char_indices().nth(WIDEST) {
            line.truncate(end);
            line.push('\u{2026}');
            line.shrink_to_fit();
        }
        if self.kept.len() == MOST {
            self.kept.pop_front();
            self.gone = self.gone.saturating_add(1);
        }
        self.kept.push_back(line);
    }

    pub(crate) fn lines(&self) -> Vec<String> {
        let gone = match self.gone {
            0 => None,
            1 => Some("[1 earlier line left out]".to_owned()),
            gone => Some(format!("[{gone} earlier lines left out]")),
        };
        gone.into_iter().chain(self.kept.iter().cloned()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_stay() {
        let mut said = Said::default();
        for number in 0..MOST + 3 {
            said.add(number.to_string());
        }
        let lines = said.lines();
        assert_eq!((lines.len(), lines[0].as_str(), lines[1].as_str()), (MOST + 1, "[3 earlier lines left out]", "3"));
        assert_eq!(lines.last(), Some(&(MOST + 2).to_string()));
    }

    #[test]
    fn a_wide_line_is_cut_between_its_characters() {
        let mut said = Said::default();
        said.add("\u{fc}".repeat(WIDEST));
        said.add("\u{fc}".repeat(WIDEST + 1));
        assert_eq!(said.lines(), ["\u{fc}".repeat(WIDEST), format!("{}\u{2026}", "\u{fc}".repeat(WIDEST))]);
    }
}
