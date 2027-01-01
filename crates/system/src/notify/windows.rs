//! Windows' toasts. Windows shows them only for an id that has its name and picture in the registry
//! (`HKCU\Software\Classes\AppUserModelId\<id>`), which the installer enters. It tells the program that showed a toast of the click on it, for as
//! long as that program runs and keeps the toast.

#![allow(clippy::unused_async, clippy::unused_async_trait_impl, reason = "the same interface waits on another system")]

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use tokio::sync::mpsc;
use windows::{
    Data::Xml::Dom::XmlDocument,
    Foundation::TypedEventHandler,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    core::{Error, HSTRING, Result as WindowsResult},
};

use super::{Click, NotShown, Notice, REMEMBERED, click, escaped};
use crate::APP_ID;

/// All of ours, so that a tag names one of them.
const GROUP: &str = "asya-for-git";

#[derive(Debug)]
pub(super) struct Center {
    clicked: mpsc::Sender<Click>,
    kept: Arc<Mutex<VecDeque<(String, ToastNotification)>>>,
}

impl Center {
    pub(super) async fn open(clicked: mpsc::Sender<Click>) -> Self {
        // Those of a run before this one are heard by nobody.
        let removed = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupWithId(&HSTRING::from(GROUP), &HSTRING::from(APP_ID)));
        if let Err(error) = removed {
            tracing::debug!(%error, "no old notifications were removed");
        }
        Self { clicked, kept: Arc::default() }
    }

    pub(super) async fn show(&self, notice: &Notice) -> Result<(), NotShown> {
        let (notice, clicked, kept) = (notice.clone(), self.clicked.clone(), Arc::clone(&self.kept));
        let shown = tokio::task::spawn_blocking(move || {
            let toast = show(&notice, clicked)?;
            let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            kept.retain(|(id, _)| *id != notice.id);
            if kept.len() == REMEMBERED {
                kept.pop_front();
            }
            kept.push_back((notice.id, toast));
            Ok(())
        });
        shown.await.unwrap_or_else(|error| Err(NotShown::Other(error.to_string())))
    }

    pub(super) async fn withdraw(&self, id: &str) {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).retain(|(one, _)| one != id);
        let removed = ToastNotificationManager::History()
            .and_then(|history| history.RemoveGroupedTagWithId(&HSTRING::from(id), &HSTRING::from(GROUP), &HSTRING::from(APP_ID)));
        if let Err(error) = removed {
            tracing::debug!(%error, "a notification was not taken away");
        }
    }
}

fn show(notice: &Notice, clicked: mpsc::Sender<Click>) -> Result<ToastNotification, NotShown> {
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).map_err(told)?;
    if notifier.Setting().map_err(told)? != NotificationSetting::Enabled {
        return Err(NotShown::SwitchedOff);
    }
    let toast = toast(notice, clicked).map_err(told)?;
    notifier.Show(&toast).map_err(told)?;
    Ok(toast)
}

fn toast(notice: &Notice, clicked: mpsc::Sender<Click>) -> WindowsResult<ToastNotification> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(xml(notice)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.SetTag(&HSTRING::from(&notice.id))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    let id = notice.id.clone();
    toast.Activated(&TypedEventHandler::new(move |_, _| {
        click(&clicked, id.clone(), None);
        Ok(())
    }))?;
    Ok(toast)
}

#[allow(clippy::needless_pass_by_value, reason = "it is what `map_err` gives")]
fn told(error: Error) -> NotShown {
    // `ELEMENT_NOT_FOUND`: the id is not in the registry, as for a program that was not installed.
    if error.code().0.cast_unsigned() == 0x8007_0490 { NotShown::Unavailable } else { NotShown::Other(error.to_string()) }
}

fn xml(notice: &Notice) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escaped(&notice.title),
        escaped(&notice.text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made, but not shown: tests put nothing on the user's screen.
    #[tokio::test]
    async fn windows_takes_what_we_write() {
        let (clicked, _clicks) = mpsc::channel(1);
        let notice = Notice::new("one", "a <b> & \"c\"", "x\ny\u{ffff}").unwrap();
        let toast = toast(&notice, clicked).unwrap();
        assert_eq!(toast.Tag().unwrap(), "one");
    }
}
