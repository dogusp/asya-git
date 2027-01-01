//! `Mentions`: what is suggested for the word at the cursor of a message. What is decided is in `mentions.rs`.

use core::pin::Pin;
use std::time::Duration;

use asya_for_git_core::Repo;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    asking::Asking,
    mentions::{self, Kind, Suggestion, Wish},
    open,
};

/// Who types on is not asked about: the service hears of a word once the fingers rest.
const REST: Duration = Duration::from_millis(200);

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(i32, from, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, inserts, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, names, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, details, READ, NOTIFY = shown_changed)]
        type Mentions = super::MentionsRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Mentions>);

        /// Looks for what fits the word that ends at the cursor. `for_co_author`: the field takes people with their address.
        #[qinvokable]
        fn look(self: Pin<&mut Mentions>, text: &QString, cursor: i32, for_co_author: bool);

        /// Suggests nothing any more.
        #[qinvokable]
        fn leave(self: Pin<&mut Mentions>);
    }

    impl cxx_qt::Threading for Mentions {}
}

/// Behind [`qobject::Mentions`]. The three lists are as long as each other.
#[derive(Default)]
pub struct MentionsRust {
    /// Where the mark of the word stands.
    from: i32,
    inserts: QStringList,
    names: QStringList,
    details: QStringList,
    count: usize,
    asking: Asking,
}

/// Without a sign-in, offline, or where the service has no such list, nothing is suggested: nobody asked for it.
async fn ask(repo: Repo, wish: Wish, for_co_author: bool) -> Vec<Suggestion> {
    tokio::time::sleep(REST).await;
    let found = if wish.kind == Kind::Person {
        repo.people(&wish.word).await.map(|people| mentions::of_people(people, for_co_author))
    } else {
        repo.issues(&wish.word).await.map(mentions::of_issues)
    };
    found.unwrap_or_else(|failure| {
        tracing::debug!(%failure, "nothing to suggest");
        Vec::new()
    })
}

impl qobject::Mentions {
    fn look(mut self: Pin<&mut Self>, text: &QString, cursor: i32, for_co_author: bool) {
        let wish = mentions::wish(&text.to_string(), usize::try_from(cursor).unwrap_or_default());
        let Some(wish) = wish.filter(|wish| !for_co_author || wish.kind == Kind::Person) else { return self.leave() };
        let from = i32::try_from(wish.from).unwrap_or_default();
        if wish.kind == Kind::Emoji {
            self.as_mut().rust_mut().asking.forget();
            self.take(from, &mentions::of_emoji(&wish.word));
            return;
        }
        // Those of another word would be wrong here; those of a shorter one stand until the new ones are there.
        if self.from != from {
            self.as_mut().take(from, &[]);
        }
        let Some(repo) = open::repo() else { return };
        let thread = self.qt_thread();
        self.rust_mut().asking.ask(thread, ask(repo, wish, for_co_author), move |object, found| object.take(from, &found));
    }

    fn take(mut self: Pin<&mut Self>, from: i32, found: &[Suggestion]) {
        {
            let mut object = self.as_mut().rust_mut();
            (object.from, object.count) = (from, found.len());
            object.inserts = texts(found.iter().map(|one| one.insert.as_str()));
            object.names = texts(found.iter().map(|one| one.name.as_str()));
            object.details = texts(found.iter().map(|one| one.detail.as_str()));
        }
        self.shown_changed();
    }

    fn leave(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().asking.forget();
        if self.count > 0 {
            self.take(-1, &[]);
        } else {
            self.rust_mut().from = -1;
        }
    }
}
