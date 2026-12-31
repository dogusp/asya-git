//! The desktop portal: calls whose answer comes later, as a signal, because the user may be asked something first.
//! (<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Request.html>)

use std::{collections::HashMap, fmt::Write as _};

use futures_util::StreamExt as _;
use zbus::{OwnedVariant, Proxy, Variant, export::serde::Serialize};

pub(crate) const NAME: &str = "org.freedesktop.portal.Desktop";
pub(crate) const PATH: &str = "/org/freedesktop/portal/desktop";

pub(crate) type Options<'a> = HashMap<&'static str, Variant<'a>>;

/// How a request ended that was not fulfilled.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// There is no portal, or it has not this part.
    Absent,
    /// The user closed the question.
    Dismissed,
    /// Anything else.
    Failed(String),
}

impl From<zbus::Error> for Refusal {
    fn from(error: zbus::Error) -> Self {
        if super::is_absent(&error) { Self::Absent } else { Self::Failed(error.to_string()) }
    }
}

/// The part `interface` of the portal.
pub(crate) async fn part<'a>(bus: &zbus::Connection, interface: &'static str) -> zbus::Result<Proxy<'a>> {
    Proxy::new(bus, NAME, PATH, interface).await
}

/// Calls `method` with the body that `body` makes of the options, and waits until the portal has done it.
pub(crate) async fn request<'a, B>(
    bus: &zbus::Connection,
    interface: &'static str,
    method: &'static str,
    mut options: Options<'a>,
    body: impl FnOnce(Options<'a>) -> B,
) -> Result<(), Refusal>
where
    B: Serialize + zbus::DynamicType,
{
    let token = token()?;
    let us = bus.unique_name().ok_or(Refusal::Absent)?.as_str().trim_start_matches(':').replace('.', "_");
    let handle = format!("{PATH}/request/{us}/{token}");
    // Listened for before the call: the answer may be faster than the reply.
    let ours = Proxy::new(bus, NAME, handle, "org.freedesktop.portal.Request").await?;
    let mut answers = ours.receive_signal("Response").await?;
    let mut ends = ours.receive_owner_changed().await?;
    options.insert("handle_token", Variant::from(token));
    let body = body(options);
    part(bus, interface).await?.call_method(method, &body).await?;
    loop {
        tokio::select! {
            // What the portal said before it ended counts.
            biased;
            answer = answers.next() => {
                let answer = answer.ok_or_else(|| Refusal::Failed("the connection to the desktop ended".to_owned()))?;
                let (code, _): (u32, HashMap<String, OwnedVariant>) = answer.body().deserialize()?;
                return match code {
                    0 => Ok(()),
                    1 => Err(Refusal::Dismissed),
                    _ => Err(Refusal::Failed("the desktop could not do it".to_owned())),
                };
            }
            // It may only just have been started by the call; that is news of an owner, not of its end.
            owner = ends.next() => {
                if !matches!(owner, Some(Some(_))) {
                    return Err(Refusal::Failed("the desktop portal ended".to_owned()));
                }
            }
        }
    }
}

/// A name for a request that no other program can guess.
fn token() -> Result<String, Refusal> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| Refusal::Failed(error.to_string()))?;
    Ok(bytes.iter().fold("asya_for_git_".to_owned(), |mut text, byte| {
        // Writing to a string does not fail.
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_a_part_of_an_object_path_and_new_each_time() {
        let one = token().unwrap();
        assert!(one.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'));
        assert_ne!(one, token().unwrap());
    }
}
