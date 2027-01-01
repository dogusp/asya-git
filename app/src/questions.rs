//! What the user has to decide before something goes on, for every screen: one dialog, one question at a time (docs/DESIGN.md §5). Questions can be
//! asked from any thread. [`crate::doing`] asks those that the core answers a command with.
//!
//! All texts are plain; names from a repository can stand in them.

use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use asya_for_git_model::RepositoryId;
use asya_for_git_store::Settings;

use crate::{
    desk::{self, News},
    notices::Act,
};

/// So many files are named; the others are counted.
const NAMED: usize = 10;

/// An answer.
#[derive(Clone)]
struct Way {
    words: String,
    deletes: bool,
    act: Act,
}

/// Something to decide.
#[derive(Clone)]
pub struct Question {
    title: String,
    text: String,
    lines: Vec<String>,
    ways: Vec<Way>,
    leave: &'static str,
    never_again: Option<fn(&mut Settings)>,
    of: Option<RepositoryId>,
}

impl Question {
    /// `title` is the question, `text` says what happens and whether it can be taken back.
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self { title: title.into(), text: text.into(), lines: Vec::new(), ways: Vec::new(), leave: "Cancel", never_again: None, of: None }
    }

    /// An answer, with the verb of the title. The first one is the wanted one.
    #[must_use]
    pub fn way(mut self, words: impl Into<String>, act: impl Fn() + Send + Sync + 'static) -> Self {
        self.ways.push(Way { words: words.into(), deletes: false, act: std::sync::Arc::new(act) });
        self
    }

    /// An answer that takes something away for good or discards it. The keyboard then starts on "Cancel".
    #[must_use]
    pub fn deleting(mut self, words: impl Into<String>, act: impl Fn() + Send + Sync + 'static) -> Self {
        self.ways.push(Way { words: words.into(), deletes: true, act: std::sync::Arc::new(act) });
        self
    }

    /// What it is about, one per line: the first ten, and how many more there are.
    #[must_use]
    pub fn about(mut self, all: impl IntoIterator<Item = String>) -> Self {
        let mut all = all.into_iter();
        self.lines = all.by_ref().take(NAMED).collect();
        let more = all.count();
        if more > 0 {
            self.lines.push(format!("and {more} more"));
        }
        self
    }

    /// Other words than "Cancel" for going away from it.
    #[must_use]
    pub const fn leaving(mut self, words: &'static str) -> Self {
        self.leave = words;
        self
    }

    /// With a box "Don't ask again", which changes the settings like this once an answer is given.
    #[must_use]
    pub fn with_never_again(mut self, change: fn(&mut Settings)) -> Self {
        self.never_again = Some(change);
        self
    }

    /// It is about this repository and goes when that is left.
    #[must_use]
    pub const fn of(mut self, repository: RepositoryId) -> Self {
        self.of = Some(repository);
        self
    }
}

/// What QML draws.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Shown {
    /// Another number, another question. 0 for none.
    pub(crate) number: i32,
    pub(crate) title: String,
    pub(crate) text: String,
    pub(crate) lines: Vec<String>,
    pub(crate) ways: Vec<String>,
    /// The first way deletes.
    pub(crate) deletes: bool,
    pub(crate) leave: &'static str,
    pub(crate) can_stop_asking: bool,
}

struct Questions {
    /// The first is shown.
    all: VecDeque<(i32, Question)>,
    last: i32,
}

static QUESTIONS: Mutex<Questions> = Mutex::new(Questions { all: VecDeque::new(), last: 0 });

fn change<R>(change: impl FnOnce(&mut Questions) -> R) -> R {
    let answer = change(&mut QUESTIONS.lock().unwrap_or_else(PoisonError::into_inner));
    desk::news().tell(&News::Questions);
    answer
}

/// Asks. It is shown when those before it are answered.
pub fn ask(question: Question) {
    change(|questions| questions.add(question));
}

/// Another repository is open: what was asked about those before makes no sense any more.
pub(crate) fn forget_all_but(open: Option<RepositoryId>) {
    change(|questions| questions.all.retain(|(_, question)| question.of.is_none() || question.of == open));
}

pub(crate) fn shown() -> Shown {
    QUESTIONS.lock().unwrap_or_else(PoisonError::into_inner).shown()
}

/// The dialog of this question is closed: with one of its ways, or with none. One that is not asked any more is passed over, so that no answer can
/// reach another question than the one that was read.
pub(crate) fn answer(number: i32, way: Option<usize>, never_again: bool) {
    let Some(question) = change(|questions| questions.take(number)) else { return };
    let Some(way) = way.and_then(|way| question.ways.into_iter().nth(way)) else { return };
    if let Some(change) = question.never_again.filter(|_| never_again) {
        desk::change_settings(change);
    }
    (way.act)();
}

impl Questions {
    fn add(&mut self, question: Question) {
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.all.push_back((self.last, question));
    }

    fn take(&mut self, number: i32) -> Option<Question> {
        let place = self.all.iter().position(|(known, _)| *known == number)?;
        self.all.remove(place).map(|(_, question)| question)
    }

    fn shown(&self) -> Shown {
        let Some((number, question)) = self.all.front() else { return Shown::default() };
        Shown {
            number: *number,
            title: question.title.clone(),
            text: question.text.clone(),
            lines: question.lines.clone(),
            ways: question.ways.iter().map(|way| way.words.clone()).collect(),
            deletes: question.ways.first().is_some_and(|way| way.deletes),
            leave: question.leave,
            can_stop_asking: question.never_again.is_some(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn questions() -> Questions {
        Questions { all: VecDeque::new(), last: 0 }
    }

    #[test]
    fn one_after_the_other_and_each_answer_to_its_own_question() {
        let mut all = questions();
        assert_eq!(all.shown(), Shown::default());
        all.add(Question::new("Discard bow?", "It goes to the trash.").deleting("Discard", || {}));
        all.add(Question::new("Merge or rebase?", "Both sides have commits.").way("Merge", || {}).way("Rebase", || {}));
        let first = all.shown();
        assert_eq!((first.number, first.title.as_str(), first.deletes, first.leave), (1, "Discard bow?", true, "Cancel"));
        assert!(all.take(1).is_some());
        assert!(all.take(1).is_none(), "pressed twice, it counts once");
        assert_eq!((all.shown().number, all.shown().ways), (2, vec!["Merge".to_owned(), "Rebase".to_owned()]));
        assert!(!all.shown().deletes);
    }

    #[test]
    fn ten_files_are_named_and_the_others_counted() {
        let names = |count: usize| (0..count).map(|number| format!("plank-{number}")).collect::<Vec<_>>();
        assert_eq!(Question::new("", "").about(names(10)).lines.len(), 10);
        let many = Question::new("", "").about(names(22)).lines;
        assert_eq!((many.len(), many.last().map(String::as_str)), (11, Some("and 12 more")));
    }
}
