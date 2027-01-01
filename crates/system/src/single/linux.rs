//! The session bus: whoever has the application's name is the first. What the name offers is `org.freedesktop.Application` of the Desktop Entry
//! Specification, so desktops can also open the application through it.

use std::{collections::HashMap, io};

use tokio::{
    sync::mpsc::{self, error::TrySendError},
    time::{Instant, sleep},
};
use zbus::{
    Connection, OwnedVariant, Variant,
    connection::Builder,
    fdo::{Error as Fdo, RequestNameFlags},
    interface,
};

use super::{Arrived, Instance, PAUSE, Place, QUEUE, Request, SingleError, Start, TRYING, token};
use crate::{APP_ID, linux::is_absent};

const APPLICATION: &str = "org.freedesktop.Application";
/// The application's name as the specification makes a path of it.
const PATH: &str = "/io/github/dogusp/asya_for_git";
/// How many addresses are taken at once, from whoever opens many.
const AT_ONCE: usize = 8;

/// The connection that has the name, for as long as it is there.
#[derive(Debug)]
pub(super) struct Name(#[allow(dead_code, reason = "held, not read")] Connection);

pub(super) async fn claim(bus: Builder<'_>, request: &Request, activation: Option<&str>) -> Result<Option<Start>, SingleError> {
    let (sender, arrived) = mpsc::channel(QUEUE);
    // It answers before it has the name, so that no call comes too early.
    let bus = match bus.serve_at(PATH, Application(sender)).build().await {
        Ok(bus) => bus,
        Err(error) => {
            tracing::info!(%error, "there is no session bus");
            return Ok(None);
        }
    };
    let end = Instant::now() + TRYING;
    loop {
        match bus.request_name_with_flags(APP_ID, RequestNameFlags::DO_NOT_QUEUE).await {
            Ok(_) => return Ok(Some(Start::First(Instance { arrived, _place: Place::Name(Name(bus)) }))),
            Err(zbus::Error::NameTaken) => {}
            Err(error) => return Err(SingleError::Other(io::Error::other(error))),
        }
        match hand_over(&bus, request, activation).await {
            Ok(()) => return Ok(Some(Start::HandedOver)),
            // It ends just now, so the name will be free.
            Err(error) if is_ending(&error) && Instant::now() < end => sleep(PAUSE).await,
            Err(error) => {
                tracing::warn!(%error, "the first program did not take it");
                return Err(SingleError::NotAnswering);
            }
        }
    }
}

fn is_ending(error: &zbus::Error) -> bool {
    is_absent(error) || matches!(error, zbus::Error::FDO(error) if matches!(**error, Fdo::NoReply(_) | Fdo::Disconnected(_)))
}

async fn hand_over(bus: &Connection, request: &Request, activation: Option<&str>) -> zbus::Result<()> {
    let more: HashMap<&str, Variant<'_>> = activation.map(|token| ("activation-token", Variant::from(token))).into_iter().collect();
    match request.to_address() {
        Some(address) => bus.call_method(Some(APP_ID), PATH, Some(APPLICATION), "Open", &(vec![address], more)).await,
        None => bus.call_method(Some(APP_ID), PATH, Some(APPLICATION), "Activate", &(more,)).await,
    }
    .map(drop)
}

struct Application(mpsc::Sender<Arrived>);

impl Application {
    async fn arrive(&self, address: Option<String>, more: &HashMap<String, OwnedVariant>) -> zbus::fdo::Result<()> {
        // A folder is looked at on the disk.
        let request = tokio::task::spawn_blocking(move || Request::from_travelled(address.as_deref()));
        let request = request.await.map_err(|error| Fdo::Failed(error.to_string()))?;
        let request = request.map_err(|error| Fdo::InvalidArgs(error.to_string()))?;
        let activation = more.get("activation-token").and_then(|value| <&str>::try_from(value).ok());
        let arrived = Arrived { request, activation: token(activation) };
        self.0.try_send(arrived).map_err(|error| match error {
            // The window does not take them, or somebody sends far too many.
            TrySendError::Full(_) => Fdo::LimitsExceeded("busy".to_owned()),
            TrySendError::Closed(_) => Fdo::Disconnected("ending".to_owned()),
        })
    }
}

#[interface(name = "org.freedesktop.Application")]
impl Application {
    async fn activate(&self, more: HashMap<String, OwnedVariant>) -> zbus::fdo::Result<()> {
        self.arrive(None, &more).await
    }

    async fn open(&self, addresses: Vec<String>, more: HashMap<String, OwnedVariant>) -> zbus::fdo::Result<()> {
        if addresses.len() > AT_ONCE {
            return Err(Fdo::LimitsExceeded("too many at once".to_owned()));
        }
        for address in addresses {
            self.arrive(Some(address), &more).await?;
        }
        Ok(())
    }

    /// The desktop entry has no actions.
    #[allow(clippy::unused_self, clippy::needless_pass_by_value, reason = "the interface of the desktop has them")]
    fn activate_action(&self, name: String, parameter: Vec<OwnedVariant>, more: HashMap<String, OwnedVariant>) -> zbus::fdo::Result<()> {
        let _ = (name, parameter, more);
        Err(Fdo::NotSupported("there are no actions".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::linux::test_bus::TestBus;

    async fn start(bus: &TestBus, request: &Request, activation: Option<&str>) -> Result<Start, SingleError> {
        claim(Builder::address(bus.address.as_str()), request, activation).await.map(|start| start.expect("the bus is there"))
    }

    #[tokio::test]
    async fn the_second_hands_over_and_the_next_first_is_a_new_one() {
        let bus = TestBus::start().await;
        let Start::First(mut first) = start(&bus, &Request::Show, None).await.unwrap() else { panic!("it is the first") };
        let folder = Request::from_folder(Path::new("/a b/ü%")).unwrap();
        let address = Request::from_address("https://example.org/a").unwrap();
        for (request, activation) in [(Request::Show, Some("t")), (folder, None), (address, Some("u"))] {
            assert!(matches!(start(&bus, &request, activation).await.unwrap(), Start::HandedOver));
            assert_eq!(first.next().await, Some(Arrived { request, activation: activation.map(str::to_owned) }));
        }
        drop(first);
        // The bus learns of the end a little later; a start in between tries again by itself.
        assert!(matches!(start(&bus, &Request::Show, None).await.unwrap(), Start::First(_)));
    }

    #[tokio::test]
    async fn a_start_during_a_slow_end_is_the_first_afterwards() {
        let bus = TestBus::start().await;
        let Start::First(mut one) = start(&bus, &Request::Show, None).await.unwrap() else { panic!("it is the first") };
        one.stop_taking();
        assert_eq!(one.next().await, None);
        let address = bus.address.clone();
        let next = tokio::spawn(async move { claim(Builder::address(address.as_str()), &Request::Show, None).await });
        sleep(10 * PAUSE).await;
        assert!(!next.is_finished(), "it waits, and gives its request to nobody");
        drop(one);
        assert!(matches!(next.await.unwrap().unwrap(), Some(Start::First(_))));
    }

    #[tokio::test]
    async fn without_a_bus_it_is_not_decided_here() {
        assert!(claim(Builder::address("unix:path=/not/there"), &Request::Show, None).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn what_others_send_is_checked() {
        let bus = TestBus::start().await;
        let Start::First(mut first) = start(&bus, &Request::Show, None).await.unwrap() else { panic!("it is the first") };
        let other = bus.connect().await;
        let more: HashMap<&str, Variant<'_>> = HashMap::from([("activation-token", Variant::from(7_u32))]);
        for addresses in [vec!["http://example.org"], vec!["--help"], vec!["https://example.org"; AT_ONCE + 1]] {
            let answer = other.call_method(Some(APP_ID), PATH, Some(APPLICATION), "Open", &(addresses, &more)).await;
            assert!(answer.is_err());
        }
        other.call_method(Some(APP_ID), PATH, Some(APPLICATION), "Activate", &(&more,)).await.unwrap();
        assert_eq!(first.next().await, Some(Arrived { request: Request::Show, activation: None }));
    }

    #[tokio::test]
    async fn a_window_that_takes_nothing_is_not_answering() {
        let bus = TestBus::start().await;
        let Start::First(_first) = start(&bus, &Request::Show, None).await.unwrap() else { panic!("it is the first") };
        for _ in 0..QUEUE {
            assert!(matches!(start(&bus, &Request::Show, None).await.unwrap(), Start::HandedOver));
        }
        assert!(matches!(start(&bus, &Request::Show, None).await, Err(SingleError::NotAnswering)));
    }
}
