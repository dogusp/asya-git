//! Where the window stood the last time, and where it can stand now: a screen may be gone, or smaller.

use asya_for_git_store::WindowPlace;

/// The smallest the window gets, as in `Theme.qml`.
pub(crate) const SMALLEST: (i32, i32) = (960, 660);
/// So much of the title bar has to be on a screen, or nobody could take hold of it.
const REACHABLE: (i32, i32) = (160, 32);

/// A rectangle on the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

impl Area {
    /// How much of both there is in width and height.
    fn shared(self, other: Self) -> (i32, i32) {
        let along = |start: i32, length: i32, other_start: i32, other_length: i32| {
            start.saturating_add(length).min(other_start.saturating_add(other_length)) - start.max(other_start)
        };
        (along(self.left, self.width, other.left, other.width), along(self.top, self.height, other.top, other.height))
    }
}

/// How the window opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Opening {
    pub(crate) width: i32,
    pub(crate) height: i32,
    /// Its corner; None if the desktop chooses.
    pub(crate) corner: Option<(i32, i32)>,
}

impl Opening {
    /// What Qt has to be told where it puts a title bar of this height on top of the window it was told (macOS). Without it the window would be higher and
    /// further up with every start. It always gets a corner: Qt puts a large one at the top of the screen, and its title bar above that.
    pub(crate) fn without_title(self, title: i32, rooms: &[Area]) -> Self {
        let corner = self.corner.or_else(|| {
            let room = rooms.first()?;
            Some((room.left + (room.width - self.width) / 2, room.top + (room.height - self.height) / 2))
        });
        Self { height: self.height - title, corner: corner.map(|(left, top)| (left, top + title)), ..self }
    }
}

/// How the window opens on the desktop there is now. `rooms` is the room on each screen, the main screen first.
pub(crate) fn opening(last: &WindowPlace, rooms: &[Area]) -> Opening {
    let size = |length: u32, least: i32| i32::try_from(length).unwrap_or(i32::MAX).max(least);
    let (width, height) = (size(last.width, SMALLEST.0), size(last.height, SMALLEST.1));
    let found = last.corner.and_then(|(left, top)| {
        rooms.iter().copied().find(|room| {
            // As wide as it will be there.
            let bar = Area { left, top, width: width.min(room.width), height: REACHABLE.1 };
            let (across, down) = bar.shared(*room);
            across >= REACHABLE.0 && down >= REACHABLE.1
        })
    });
    let Some(room) = found.or_else(|| rooms.first().copied()) else { return Opening { width, height, corner: None } };
    // A screen with less room than our smallest gets a window as large as itself.
    let (width, height) = (width.min(room.width), height.min(room.height));
    Opening { width, height, corner: found.and(last.corner) }
}

/// Notes where the window is now. While it fills the screen, its size and corner are those it goes back to and stay.
pub(crate) fn note(place: &mut WindowPlace, seen: Area, corner_is_known: bool, is_maximised: bool, is_full_screen: bool) {
    // From full screen it may go back to maximised, which is not said then.
    if !is_full_screen {
        place.maximised = is_maximised;
    }
    place.full_screen = is_full_screen;
    if is_maximised || is_full_screen {
        return;
    }
    if let (Ok(width), Ok(height)) = (u32::try_from(seen.width), u32::try_from(seen.height))
        && width > 0
        && height > 0
    {
        (place.width, place.height) = (width, height);
        place.corner = corner_is_known.then_some((seen.left, seen.top));
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const MAIN: Area = Area { left: 0, top: 0, width: 1920, height: 1040 };
    const LEFT: Area = Area { left: -2560, top: -200, width: 2560, height: 1400 };

    fn last(width: u32, height: u32, corner: Option<(i32, i32)>) -> WindowPlace {
        let mut place = WindowPlace::default();
        (place.width, place.height, place.corner) = (width, height, corner);
        place
    }

    #[test]
    fn it_opens_where_it_was() {
        let place = last(1300, 900, Some((-2000, 0)));
        assert_eq!(opening(&place, &[MAIN, LEFT]), Opening { width: 1300, height: 900, corner: Some((-2000, 0)) });
    }

    #[test]
    fn a_screen_that_is_gone_takes_no_window_along() {
        let place = last(1300, 900, Some((-2000, 0)));
        assert_eq!(opening(&place, &[MAIN]), Opening { width: 1300, height: 900, corner: None });
        // Only a sliver of its bar would be there, or the bar would be above the screen.
        assert_eq!(opening(&last(1300, 900, Some((1900, 100))), &[MAIN]).corner, None);
        assert_eq!(opening(&last(1300, 900, Some((100, -20))), &[MAIN]).corner, None);
    }

    #[test]
    fn it_is_never_larger_than_the_screen() {
        assert_eq!(opening(&last(4000, 3000, None), &[MAIN]), Opening { width: 1920, height: 1040, corner: None });
        let small = Area { width: 800, height: 600, ..MAIN };
        assert_eq!(opening(&last(10, 10, None), &[small]), Opening { width: 800, height: 600, corner: None });
        assert_eq!(opening(&last(10, 10, None), &[]), Opening { width: 960, height: 660, corner: None });
    }

    #[test]
    fn a_title_bar_that_qt_adds_makes_it_neither_higher_nor_moves_it() {
        // Below the menu bar of a Mac.
        let room = Area { left: 0, top: 30, width: 1024, height: 706 };
        let added = |told: Opening| (told.corner.map(|(left, top)| (left, top - 32)), told.width, told.height + 32);
        let first = opening(&last(1280, 800, None), &[room]).without_title(32, &[room]);
        assert_eq!(added(first), (Some((0, 30)), 1024, 706), "the whole room, and not above it");
        let again = opening(&last(980, 670, Some((20, 40))), &[room]).without_title(32, &[room]);
        assert_eq!(added(again), (Some((20, 40)), 980, 670));
        assert_eq!(opening(&last(1000, 700, None), &[MAIN]).without_title(28, &[MAIN]).corner, Some((460, 198)), "in the middle");
        assert_eq!(opening(&last(1000, 700, None), &[]).without_title(28, &[]).corner, None);
    }

    #[test]
    fn what_fills_the_screen_is_not_its_size() {
        let mut place = last(1300, 900, Some((5, 6)));
        note(&mut place, MAIN, true, true, false);
        assert_eq!((place.width, place.height, place.corner, place.maximised), (1300, 900, Some((5, 6)), true));
        note(&mut place, MAIN, true, false, true);
        assert!(place.maximised && place.full_screen, "it goes back to maximised");
        note(&mut place, Area { left: 1, top: 2, width: 1000, height: 700 }, false, false, false);
        assert_eq!((place.width, place.height, place.corner, place.maximised, place.full_screen), (1000, 700, None, false, false));
    }

    proptest! {
        #[test]
        fn wherever_it_opens_its_bar_can_be_reached(width: u32, height: u32, corner: Option<(i32, i32)>) {
            let opening = opening(&last(width, height, corner), &[MAIN, LEFT]);
            prop_assert!(opening.width <= LEFT.width && opening.height <= LEFT.height);
            if let Some((left, top)) = opening.corner {
                let bar = Area { left, top, width: opening.width, height: REACHABLE.1 };
                let is_reached = [MAIN, LEFT].iter().any(|room| {
                    let (across, down) = bar.shared(*room);
                    across >= REACHABLE.0 && down >= REACHABLE.1
                });
                prop_assert!(is_reached);
            }
        }
    }
}
