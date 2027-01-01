//! `AppKit`. Its changes are told through the application's main loop, which Qt runs.
#![allow(clippy::unused_async, reason = "the same interface waits on another system")]
#![allow(unsafe_code, reason = "Apple's calls for listening have no safe form; everything else here is safe")]

use std::{
    ptr::NonNull,
    sync::{Once, OnceLock},
};

use block2::RcBlock;
use objc2_app_kit::{
    NSColor, NSColorSpace, NSSystemColorsDidChangeNotification, NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSOperationQueue, NSString, NSUserDefaults};
use tokio::sync::watch;

use super::{Appearance, Rgb, Scheme, tell};

/// Everybody who follows. The listening itself goes on for as long as the program, as what stands for it may not change threads.
static CHANGES: OnceLock<watch::Sender<Appearance>> = OnceLock::new();

/// Hands on what the one listener hears.
#[derive(Debug)]
pub(super) struct Source(tokio::task::JoinHandle<()>);

impl Drop for Source {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn follow(sender: watch::Sender<Appearance>) -> Source {
    static LISTENING: Once = Once::new();
    let changes = CHANGES.get_or_init(|| watch::channel(read()).0);
    let mut values = changes.subscribe();
    LISTENING.call_once(listen);
    tell(&sender, read());
    Source(tokio::spawn(async move {
        while values.changed().await.is_ok() {
            tell(&sender, *values.borrow_and_update());
        }
    }))
}

fn listen() {
    let block = RcBlock::new(|_: NonNull<NSNotification>| {
        if let Some(changes) = CHANGES.get() {
            tell(changes, read());
        }
    });
    let queue = NSOperationQueue::mainQueue();
    let add = |center: &NSNotificationCenter, name: &NSString| {
        // SAFETY: the name is one of Apple's, no object is asked for, and the block holds nothing, so it may run on any thread.
        let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, Some(&queue), &block) };
        // The centre keeps it. Letting go of this one would not stop it, only make it impossible to.
        drop(observer);
    };
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    // SAFETY: a constant of AppKit's, there for as long as the program.
    add(&workspace, unsafe { NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification });
    // SAFETY: as above.
    add(&NSNotificationCenter::defaultCenter(), unsafe { NSSystemColorsDidChangeNotification });
    // Apple's own name for it, which every application that follows the look listens for.
    add(&NSDistributedNotificationCenter::defaultCenter(), &NSString::from_str("AppleInterfaceThemeChangedNotification"));
}

fn read() -> Appearance {
    let workspace = NSWorkspace::sharedWorkspace();
    // It is there only while the look is dark.
    let style = NSUserDefaults::standardUserDefaults().stringForKey(&NSString::from_str("AppleInterfaceStyle"));
    let accent = NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace());
    Appearance {
        scheme: if style.is_some_and(|style| style.to_string() == "Dark") { Scheme::Dark } else { Scheme::Light },
        accent: accent.and_then(|colour| {
            // A colour of a wider space can lie a little outside.
            Rgb::from_parts([colour.redComponent(), colour.greenComponent(), colour.blueComponent()].map(|part| part.clamp(0.0, 1.0)))
        }),
        has_more_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        has_less_motion: workspace.accessibilityDisplayShouldReduceMotion(),
        theme: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mac_answers() {
        let appearance = read();
        assert_ne!(appearance.scheme, Scheme::Unknown);
        assert!(appearance.accent.is_some());
    }
}
