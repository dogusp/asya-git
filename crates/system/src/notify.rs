//! Notifications of the system, and the click on one.
//!
//! | System | File | Through |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | `org.freedesktop.Notifications`; in Flatpak the notification portal |
//! | Windows | `windows.rs` | toasts, under the id that the installer enters into the registry |
//! | macOS | `macos.rs` | the notification centre, for an app in its bundle; macOS asks the user once |
//!
//! None can be relied on: the user may have switched them off. So the window says everything, too.

use tokio::sync::mpsc;

#[cfg(target_os = "linux")]
#[path = "notify/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "notify/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "notify/windows.rs"]
mod here;

/// The longest id. Windows takes no longer one.
const ID_MAX: usize = 64;
/// As much of a title and a text as any system shows, in characters.
const TITLE_MAX: usize = 200;
const TEXT_MAX: usize = 1000;
/// How many clicks wait to be taken.
const QUEUE: usize = 16;
/// How many notifications are remembered. An older one still shows, and a click on it does nothing.
#[cfg(any(windows, target_os = "linux"))]
const REMEMBERED: usize = 64;

/// What is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    id: String,
    title: String,
    text: String,
}

/// An id that not every system takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the id of a notification has 1 to {ID_MAX} letters, digits, `.`, `_` and `-`")]
pub struct BadId;

impl Notice {
    /// A notification under `id`, which comes back with the click. One with the same id takes the place of the one before.
    ///
    /// Title and text are plain text, whoever wrote it; what is too long is cut.
    ///
    /// # Errors
    ///
    /// [`BadId`].
    pub fn new(id: &str, title: &str, text: &str) -> Result<Self, BadId> {
        let is_good = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        if id.is_empty() || id.len() > ID_MAX || !id.bytes().all(is_good) {
            return Err(BadId);
        }
        Ok(Self { id: id.to_owned(), title: shown(title, TITLE_MAX), text: shown(text, TEXT_MAX) })
    }
}

/// `text` without characters that steer something, and not longer than `most`.
fn shown(text: &str, most: usize) -> String {
    let mut letters = text.chars().filter(|letter| !letter.is_control() || *letter == '\n');
    let mut shown: String = letters.by_ref().take(most).collect();
    if letters.next().is_some() {
        shown.pop();
        shown.push('…');
    }
    shown
}

/// The user clicked on a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Click {
    /// The id it was shown under.
    pub id: String,
    /// With this token the window may come to the front (Wayland, X11).
    pub activation: Option<String>,
}

/// Why a notification is not there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotShown {
    /// This desktop has none.
    #[error("this desktop shows no notifications")]
    Unavailable,
    /// The user, or whoever looks after the computer, switched them off.
    #[error("notifications are switched off in the system's settings")]
    SwitchedOff,
    /// Anything else, in the system's words.
    #[error("the notification was not shown: {0}")]
    Other(String),
}

/// Shows notifications.
#[derive(Debug)]
pub struct Notifier(here::Center);

/// The clicks on them.
#[derive(Debug)]
pub struct Clicks(mpsc::Receiver<Click>);

impl Clicks {
    /// The next one. `None` when there is no [`Notifier`] any more.
    pub async fn next(&mut self) -> Option<Click> {
        self.0.recv().await
    }
}

impl Notifier {
    /// Gets ready. Where there are no notifications, [`Notifier::show`] says so. On a Mac this belongs to the start of the application, before
    /// its loop runs, so that a click that started it is heard.
    pub async fn open() -> (Self, Clicks) {
        let (clicked, clicks) = mpsc::channel(QUEUE);
        (Self(here::Center::open(clicked).await), Clicks(clicks))
    }

    /// Shows `notice`.
    ///
    /// # Errors
    ///
    /// [`NotShown`].
    pub async fn show(&self, notice: &Notice) -> Result<(), NotShown> {
        self.0.show(notice).await
    }

    /// Takes the one under `id` away, because what it says is settled. That there is none is no error.
    pub async fn withdraw(&self, id: &str) {
        self.0.withdraw(id).await;
    }
}

/// Hands a click on. If nobody took the ones before, the window is not listening, and this one is dropped.
fn click(clicked: &mpsc::Sender<Click>, id: String, activation: Option<String>) {
    if clicked.try_send(Click { id, activation }).is_err() {
        tracing::debug!("nobody took the click on a notification");
    }
}

/// Text for the inside of an element of XML or HTML.
#[cfg(any(windows, target_os = "linux", test))]
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            // XML has no way to write these two.
            '\u{fffe}' | '\u{ffff}' => {}
            letter => escaped.push(letter),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_one_that_every_system_takes() {
        for id in ["a", "pull-request.12_x", &"x".repeat(ID_MAX)] {
            Notice::new(id, "", "").unwrap();
        }
        for id in ["", "a b", "a/b", "ü", &"x".repeat(ID_MAX + 1)] {
            assert_eq!(Notice::new(id, "", ""), Err(BadId), "{id}");
        }
    }

    #[test]
    fn text_is_cut_and_steers_nothing() {
        let notice = Notice::new("a", "a\u{1b}[31m\0b", &"ü".repeat(TEXT_MAX + 1)).unwrap();
        assert_eq!(notice.title, "a[31mb");
        assert_eq!(notice.text.chars().count(), TEXT_MAX);
        assert!(notice.text.ends_with("ü…"));
        assert_eq!(shown("a\nb", 3), "a\nb");
    }

    #[test]
    fn markup_is_only_text() {
        assert_eq!(escaped("<a href=\"x\">&\u{ffff}"), "&lt;a href=&quot;x&quot;&gt;&amp;");
    }

    #[tokio::test]
    async fn a_click_nobody_takes_is_dropped() {
        let (clicked, clicks) = mpsc::channel(1);
        click(&clicked, "a".to_owned(), None);
        click(&clicked, "b".to_owned(), None);
        drop(clicked);
        let mut clicks = Clicks(clicks);
        assert_eq!(clicks.next().await, Some(Click { id: "a".to_owned(), activation: None }));
        assert_eq!(clicks.next().await, None);
    }
}
