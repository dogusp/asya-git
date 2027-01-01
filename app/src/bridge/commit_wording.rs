//! `CommitWording`: the message of commits that are made again, for its dialog. The dialog stays until it was done, as the message is nowhere else.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use tokio_util::sync::CancellationToken;

use crate::{
    doing::Ended,
    history::rewriting::{self, Wording},
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, title, READ, CONSTANT)]
        #[qproperty(QString, button, READ, CONSTANT)]
        #[qproperty(QString, summary, READ, CONSTANT)]
        #[qproperty(QString, description, READ, CONSTANT)]
        #[qproperty(bool, pushed, READ, CONSTANT)]
        #[qproperty(bool, busy, READ, NOTIFY = busy_changed)]
        type CommitWording = super::CommitWordingRust;

        /// It runs, or has ended.
        #[qsignal]
        fn busy_changed(self: Pin<&mut CommitWording>);

        /// It was done, or a question goes on with it: the dialog can go. If it failed, that is told over the dialog, which stays with what was typed.
        #[qsignal]
        fn finished(self: Pin<&mut CommitWording>);

        /// Makes the commits again with this message.
        #[qinvokable]
        fn save(self: Pin<&mut CommitWording>, summary: &QString, description: &QString);

        /// Asks it to stop. It ends in its own orderly way, and the dialog stays.
        #[qinvokable]
        fn stop(self: &CommitWording);
    }

    impl cxx_qt::Threading for CommitWording {}
}

/// Behind [`qobject::CommitWording`].
pub struct CommitWordingRust {
    title: QString,
    button: QString,
    summary: QString,
    description: QString,
    /// These commits are at the remote already.
    pushed: bool,
    busy: bool,
    stop: Option<CancellationToken>,
    wording: Option<Wording>,
}

impl Default for CommitWordingRust {
    fn default() -> Self {
        let wording = rewriting::wording();
        let text = |of: fn(&Wording) -> &str| QString::from(wording.as_ref().map_or("", of));
        Self {
            title: text(|wording| &wording.title),
            button: text(|wording| wording.button),
            summary: text(|wording| &wording.text.summary),
            description: text(|wording| &wording.text.description),
            pushed: wording.as_ref().is_some_and(|wording| wording.is_pushed),
            busy: false,
            stop: None,
            wording,
        }
    }
}

impl qobject::CommitWording {
    fn save(mut self: Pin<&mut Self>, summary: &QString, description: &QString) {
        let Some(wording) = self.wording.clone().filter(|_| !self.busy) else { return };
        self.as_mut().rust_mut().busy = true;
        self.as_mut().busy_changed();
        let thread = self.qt_thread();
        let stop = wording.finish(&summary.to_string(), &description.to_string(), move |how| {
            // Nobody waits for it if the dialog is gone.
            let _ = thread.queue(move |mut object| {
                {
                    let mut this = object.as_mut().rust_mut();
                    (this.busy, this.stop) = (false, None);
                }
                object.as_mut().busy_changed();
                if how != Ended::Failed {
                    object.finished();
                }
            });
        });
        // What comes of it arrives on this thread, so not before this.
        self.rust_mut().stop = stop;
    }

    fn stop(&self) {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
    }
}
