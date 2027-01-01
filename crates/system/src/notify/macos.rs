//! The Mac's notification centre. It is there only for an app in its bundle: any other program is ended by the first question to it.

#![allow(clippy::unused_async, clippy::unused_async_trait_impl, reason = "the same interface waits on another system")]
#![allow(unsafe_code, reason = "a class of our own is the only way to hear of a click, and Apple's header is what vouches for its shape")]

use std::sync::{Mutex, PoisonError};

use block2::{DynBlock, RcBlock};
use objc2::{
    AnyThread as _, DefinedClass as _, define_class, msg_send,
    rc::Retained,
    runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationDefaultActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use tokio::sync::{mpsc, oneshot};

use super::{Click, NotShown, Notice, click};

define_class!(
    // SAFETY: `NSObject` asks nothing of what is made from it, and this has no `Drop` of its own.
    #[unsafe(super(NSObject))]
    #[name = "AsyaForGitNotificationDelegate"]
    #[ivars = mpsc::Sender<Click>]
    struct Listener;

    // SAFETY: `NSObjectProtocol` asks for nothing more.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: both have the shape that Apple's header gives them, and call their handler once.
    unsafe impl UNUserNotificationCenterDelegate for Listener {
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            // Whether one is shown while the window is in front was decided before.
            handler.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _: &UNUserNotificationCenter, response: &UNNotificationResponse, handler: &DynBlock<dyn Fn()>) {
            // SAFETY: a constant of Apple's, there for as long as the program.
            let itself = unsafe { UNNotificationDefaultActionIdentifier };
            if &*response.actionIdentifier() == itself {
                click(self.ivars(), response.notification().request().identifier().to_string(), None);
            }
            handler.call(());
        }
    }
);

impl Listener {
    fn new(clicked: mpsc::Sender<Click>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(clicked);
        // SAFETY: `init` of `NSObject`, as its header has it.
        unsafe { msg_send![super(this), init] }
    }
}

#[derive(Debug)]
pub(super) struct Center {
    is_in_a_bundle: bool,
}

impl Center {
    pub(super) async fn open(clicked: mpsc::Sender<Click>) -> Self {
        let is_in_a_bundle = NSBundle::mainBundle().bundleIdentifier().is_some();
        if is_in_a_bundle {
            let listener = Listener::new(clicked);
            UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*listener)));
            // The centre does not keep it, and it is needed for as long as the program.
            std::mem::forget(listener);
        }
        Self { is_in_a_bundle }
    }

    pub(super) async fn show(&self, notice: &Notice) -> Result<(), NotShown> {
        if !self.is_in_a_bundle {
            return Err(NotShown::Unavailable);
        }
        // Asks the user the first time; from then on it only says what they answered.
        let is_allowed = ask().await.map_err(|_| silent())?;
        if !is_allowed {
            return Err(NotShown::SwitchedOff);
        }
        match add(notice).await {
            Ok(None) => Ok(()),
            Ok(Some(error)) => Err(NotShown::Other(error)),
            Err(_) => Err(silent()),
        }
    }

    pub(super) async fn withdraw(&self, id: &str) {
        if self.is_in_a_bundle {
            let ids = NSArray::from_retained_slice(&[NSString::from_str(id)]);
            let center = UNUserNotificationCenter::currentNotificationCenter();
            center.removePendingNotificationRequestsWithIdentifiers(&ids);
            center.removeDeliveredNotificationsWithIdentifiers(&ids);
        }
    }
}

fn silent() -> NotShown {
    NotShown::Other("macOS gave no answer".to_owned())
}

/// Whether the user allows them. Not `async`, as `add` below, so that nothing of Apple's is held while the answer is waited for.
fn ask() -> oneshot::Receiver<bool> {
    let (answer, answered) = once();
    let done = RcBlock::new(move |is_allowed: Bool, _: *mut NSError| answer(is_allowed.as_bool()));
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &done);
    answered
}

/// Hands it to macOS; the answer is the error, if there is one.
fn add(notice: &Notice) -> oneshot::Receiver<Option<String>> {
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notice.title));
    content.setBody(&NSString::from_str(&notice.text));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&notice.id), &content, None);
    let (answer, answered) = once();
    let done = RcBlock::new(move |error: *mut NSError| {
        // SAFETY: macOS gives an error or nothing, for the length of this call.
        answer(unsafe { error.as_ref() }.map(|error| error.localizedDescription().to_string()));
    });
    UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, Some(&done));
    answered
}

/// A block may be called more than once as far as its type says, so what answers is taken out the first time.
fn once<T: 'static>() -> (impl Fn(T) + 'static, oneshot::Receiver<T>) {
    let (sender, receiver) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let answer = move |value| {
        if let Some(sender) = sender.lock().unwrap_or_else(PoisonError::into_inner).take() {
            // Nobody may wait for it any more.
            let _ = sender.send(value);
        }
    };
    (answer, receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_program_without_a_bundle_has_none() {
        let (clicked, _clicks) = mpsc::channel(1);
        let center = Center::open(clicked).await;
        assert_eq!(center.show(&Notice::new("one", "a", "b").unwrap()).await, Err(NotShown::Unavailable));
        center.withdraw("one").await;
    }
}
