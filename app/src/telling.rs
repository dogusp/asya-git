//! What comes to the user by itself (docs/DESIGN.md §6): news of their pull requests and checks, as notifications of the system while nobody looks at the
//! window and as a banner while somebody does, a question of `ssh` while nobody looks, and a newer version of the app.

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use asya_for_git_core::{About, Event, NewVersion, News};
use asya_for_git_system::notify::{Click, Clicks, Notice, Notifier};
use tokio::{sync::mpsc, time::sleep};

use crate::{
    asked, at_service, desk, notices,
    notices::{Act, Banner, Kind},
    open, shown,
};

/// A newer version is looked for once in this time.
const DAY: Duration = Duration::from_hours(24);

/// So often it is looked whether a day has passed: the clock that waits stands still while the computer sleeps.
const LOOK: Duration = Duration::from_hours(1);

/// What is heard of the core.
enum Heard {
    News(News),
    /// Something waits for the user's answer.
    Asked(u64, About),
    /// It does not any more.
    AskedNoMore(u64),
}

impl Heard {
    fn of(event: &Event) -> Option<Self> {
        match event {
            Event::News(news) => Some(Self::News(news.clone())),
            Event::Asked { number, about, .. } => Some(Self::Asked(*number, about.clone())),
            Event::AskedNoMore(number) => Some(Self::AskedNoMore(*number)),
            _ => None,
        }
    }
}

/// Shows what is new as long as the app runs.
pub(crate) async fn follow(notifier: Notifier, mut clicks: Clicks) {
    let (heard, mut news) = mpsc::unbounded_channel();
    open::events().hear(move |event| match Heard::of(event) {
        Some(news) => heard.send(news).is_ok(),
        None => !heard.is_closed(),
    });
    let mut pages = Pages::default();
    let mut can_click = true;
    loop {
        tokio::select! {
            Some(heard) = news.recv() => match heard {
                Heard::News(news) => tell(&notifier, &mut pages, news).await,
                Heard::Asked(number, about) => call(&notifier, number, &about).await,
                Heard::AskedNoMore(number) => notifier.withdraw(&id_of_question(number)).await,
            },
            click = clicks.next(), if can_click => match click {
                Some(click) => pages.open(click).await,
                // Without notifications there are no clicks; the news still come, as banners.
                None => can_click = false,
            },
            else => return,
        }
    }
}

/// The page behind each notification, by its id.
#[derive(Default)]
struct Pages(HashMap<String, String>);

impl Pages {
    /// A later one of the same kind takes the place of the one before, here as on the screen.
    fn keep(&mut self, news: &News) {
        self.0.insert(news.id.clone(), news.page.clone());
    }

    async fn open(&mut self, click: Click) {
        match self.0.remove(&click.id) {
            Some(page) => at_service::open_page(&page, click.activation.as_deref()).await,
            // A question, whose dialog is open in the window. Or one from before the last start: what it was about is not known any more.
            None => desk::news().tell(&desk::News::Front(click.activation)),
        }
    }
}

async fn tell(notifier: &Notifier, pages: &mut Pages, news: News) {
    if !open::is_active() {
        match Notice::new(&news.id, &shown::line(&news.title), &shown::lines(&news.text)) {
            Ok(notice) => match notifier.show(&notice).await {
                Ok(()) => {
                    pages.keep(&news);
                    return;
                }
                // It waits in the window then.
                Err(error) => tracing::info!(%error, "no notification"),
            },
            Err(error) => tracing::error!(%error, "a notification can't be named"),
        }
    }
    notices::show(banner(news));
}

fn id_of_question(number: u64) -> String {
    format!("question-{number}")
}

/// A push or a clone waits for an answer, and nobody works in the window. Its dialog is there in any case, and the window marks itself in the list of
/// windows (`Main.qml`), so that it is found without notifications too.
async fn call(notifier: &Notifier, number: u64, about: &About) {
    let Some((title, text)) = words_of_call(open::is_active(), desk::settings().notifications.enabled, about) else { return };
    match Notice::new(&id_of_question(number), title, text) {
        Ok(notice) => {
            if let Err(error) = notifier.show(&notice).await {
                tracing::info!(%error, "no notification");
            }
        }
        Err(error) => tracing::error!(%error, "a notification can't be named"),
    }
}

/// Title and text. None if the user is in the window, where the dialog is, or wants no notifications.
fn words_of_call(is_active: bool, is_wanted: bool, about: &About) -> Option<(&'static str, &'static str)> {
    if is_active || !is_wanted { None } else { asked::notice(about) }
}

fn banner(news: News) -> Banner {
    let page = news.page;
    Banner::new(Kind::Info, sentence(&news.title, &news.text)).with_action("Open the page", opens(page))
}

/// "samrivera approved: Longer bow". What was said is at the page.
fn sentence(title: &str, text: &str) -> String {
    match text.lines().next().map(str::trim).filter(|line| !line.is_empty()) {
        Some(about) => format!("{}: {}", shown::line(title), shown::line(about)),
        None => shown::line(title),
    }
}

fn opens(page: String) -> Act {
    Arc::new(move || {
        let page = page.clone();
        desk::spawn(async move { at_service::open_page(&page, None).await });
    })
}

/// Looks for a newer version at the start and once a day. Each is told once until the next start.
pub(crate) async fn look_for_versions() {
    let Some(core) = open::core() else { return };
    let mut told = None;
    let mut looked: Option<SystemTime> = None;
    loop {
        if is_due(looked, SystemTime::now()) {
            looked = Some(SystemTime::now());
            match core.new_version(false).await {
                Ok(Some(new)) if told.as_ref() != Some(&new.name) => {
                    told = Some(new.name.clone());
                    notices::show(of_version(new));
                }
                Ok(_) => {}
                // Nobody asked for it.
                Err(failure) => tracing::info!(%failure, "it is not known whether there is a newer version"),
            }
        }
        sleep(LOOK).await;
    }
}

/// Also if the clock was set back: then nobody knows how long ago it was.
fn is_due(looked: Option<SystemTime>, now: SystemTime) -> bool {
    looked.is_none_or(|looked| now.duration_since(looked).map_or(true, |age| age >= DAY))
}

fn of_version(new: NewVersion) -> Banner {
    let text = format!("Asya for Git {} is there. You have {}.", new.name, env!("CARGO_PKG_VERSION"));
    Banner::new(Kind::Info, text).with_action("See what is new", opens(new.page)).about("new-version")
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::RepositoryId;

    use super::*;

    fn news(page: &str) -> News {
        News {
            repository: RepositoryId(1),
            number: 12,
            id: "checks-1-12".into(),
            title: "Checks failed".into(),
            text: "Longer bow\nmore".into(),
            page: page.into(),
        }
    }

    #[test]
    fn a_banner_says_what_it_is_about() {
        assert_eq!(sentence("Checks failed", "Longer bow\nIt leaks"), "Checks failed: Longer bow");
        assert_eq!(sentence("Checks failed", ""), "Checks failed");
    }

    #[test]
    fn the_later_news_has_its_own_page() {
        let mut pages = Pages::default();
        pages.keep(&news("https://git.example/1"));
        pages.keep(&news("https://git.example/2"));
        assert_eq!(pages.0.into_iter().collect::<Vec<_>>(), [("checks-1-12".to_owned(), "https://git.example/2".to_owned())]);
    }

    #[test]
    fn the_names_of_news_are_taken_by_the_system() {
        let news = news("https://git.example/1");
        assert!(Notice::new(&news.id, &news.title, &news.text).is_ok());
    }

    #[test]
    fn a_question_is_called_out_and_taken_back_under_one_name() {
        let about = About::Notice { text: "Look".into() };
        let asked = Heard::of(&Event::Asked { number: 7, repository: None, about: about.clone() });
        assert!(matches!(asked, Some(Heard::Asked(7, same)) if same == about));
        assert!(matches!(Heard::of(&Event::AskedNoMore(7)), Some(Heard::AskedNoMore(7))));
        assert!(Heard::of(&Event::List).is_none());
        assert!(Notice::new(&id_of_question(u64::MAX), "", "").is_ok());
    }

    #[test]
    fn a_question_calls_only_who_is_not_there_and_wants_it() {
        let about = About::Password { user: "mara".into(), host: "git.example".into(), is_of_a_remote: true, again: false };
        assert_eq!(words_of_call(true, true, &about), None, "the dialog is in front of the user");
        assert_eq!((words_of_call(false, false, &about), words_of_call(true, false, &about)), (None, None));
        let (title, text) = words_of_call(false, true, &about).unwrap();
        assert!(!title.is_empty() && !text.is_empty());
        assert!(!format!("{title}{text}").contains("mara") && !format!("{title}{text}").contains("git.example"));
    }

    #[test]
    fn a_version_is_looked_for_once_a_day() {
        let start = SystemTime::UNIX_EPOCH + DAY;
        assert!(is_due(None, start));
        assert!(!is_due(Some(start), start + LOOK) && is_due(Some(start), start + DAY));
        assert!(is_due(Some(start), SystemTime::UNIX_EPOCH), "the clock was set back");
    }
}
