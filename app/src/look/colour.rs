//! Working with colours: how well one is read on another, and making one lighter or darker without another hue.

use asya_for_git_system::appearance::Rgb;

pub(super) const WHITE: Rgb = rgb(0xff_ffff);
pub(super) const BLACK: Rgb = rgb(0);

/// From `0xrrggbb`.
pub(super) const fn rgb(number: u32) -> Rgb {
    let [_, red, green, blue] = number.to_be_bytes();
    Rgb { red, green, blue }
}

const fn parts(colour: Rgb) -> [u8; 3] {
    [colour.red, colour.green, colour.blue]
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "between 0 and 255 by the clamp")]
fn part(value: f64) -> u8 {
    value.round_ties_even().clamp(0.0, 255.0) as u8
}

/// The amount of light of a part between 0 and 1.
fn light(value: f64) -> f64 {
    if value <= 0.040_45 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
}

fn lights(colour: Rgb) -> [f64; 3] {
    parts(colour).map(|part| light(f64::from(part) / 255.0))
}

/// WCAG's relative luminance.
fn luminance([red, green, blue]: [f64; 3]) -> f64 {
    0.2126 * red + 0.7152 * green + 0.0722 * blue
}

fn ratio(one: f64, other: f64) -> f64 {
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// WCAG's contrast of two colours, 1 to 21.
pub(super) fn contrast(one: Rgb, other: Rgb) -> f64 {
    ratio(luminance(lights(one)), luminance(lights(other)))
}

/// The contrast of `colour` on `ground` that has `share` of `veil` over it. That mixture is not rounded to what a screen can show.
pub(super) fn contrast_through(colour: Rgb, ground: Rgb, veil: Rgb, share: f64) -> f64 {
    let [red, green, blue] = [(ground.red, veil.red), (ground.green, veil.green), (ground.blue, veil.blue)]
        .map(|(under, over)| light((f64::from(under) + (f64::from(over) - f64::from(under)) * share) / 255.0));
    ratio(luminance(lights(colour)), luminance([red, green, blue]))
}

/// `one` with `share` of `other` in it.
pub(super) fn mix(one: Rgb, other: Rgb, share: f64) -> Rgb {
    let part = |one: u8, other: u8| part(f64::from(one) + (f64::from(other) - f64::from(one)) * share);
    Rgb { red: part(one.red, other.red), green: part(one.green, other.green), blue: part(one.blue, other.blue) }
}

/// `colour` with the least of `away` in it, in hundredths, that is good; `away` itself if nothing before it is.
pub(super) fn mixed_until(colour: Rgb, away: Rgb, is_good: impl Fn(Rgb) -> bool) -> Rgb {
    (0..100_u8).map(|share| mix(colour, away, f64::from(share) / 100.0)).find(|mixed| is_good(*mixed)).unwrap_or(away)
}

/// `colour`, darker step by step until it is good. Its hue stays, and as much of its strength as a screen can show; black if nothing is good.
pub(super) fn deepened(colour: Rgb, is_good: impl Fn(Rgb) -> bool) -> Rgb {
    const STEP: f64 = 0.002;
    if is_good(colour) {
        return colour;
    }
    let whole = Oklch::of(colour);
    let down = |from: f64| (0_u32..).map(move |step| from - STEP * f64::from(step)).take_while(|left| *left > 0.0);
    down(whole.lightness)
        .skip(1)
        .filter_map(|lightness| down(whole.chroma).chain([0.0]).find_map(|chroma| Oklch { lightness, chroma, ..whole }.to_rgb()))
        .find(|darker| is_good(*darker))
        .unwrap_or(BLACK)
}

/// A colour by lightness, strength and hue as the eye tells them apart: Björn Ottosson's Oklab (<https://bottosson.github.io/posts/oklab/>).
#[derive(Clone, Copy)]
struct Oklch {
    lightness: f64,
    chroma: f64,
    /// In radians.
    hue: f64,
}

impl Oklch {
    /// The matrices have ten digits, so a grey is this far from grey behind them.
    const ROUNDING: f64 = 1e-6;

    fn of(colour: Rgb) -> Self {
        let [red, green, blue] = lights(colour);
        let long = (0.412_221_470_8 * red + 0.536_332_536_3 * green + 0.051_445_992_9 * blue).cbrt();
        let middle = (0.211_903_498_2 * red + 0.680_699_545_1 * green + 0.107_396_956_6 * blue).cbrt();
        let short = (0.088_302_461_9 * red + 0.281_718_837_6 * green + 0.629_978_700_5 * blue).cbrt();
        let a = 1.977_998_495_1 * long - 2.428_592_205_0 * middle + 0.450_593_709_9 * short;
        let b = 0.025_904_037_1 * long + 0.782_771_766_2 * middle - 0.808_675_766_0 * short;
        let lightness = 0.210_454_255_3 * long + 0.793_617_785_0 * middle - 0.004_072_046_8 * short;
        Self { lightness, chroma: a.hypot(b), hue: b.atan2(a) }
    }

    /// None if no screen has it.
    fn to_rgb(self) -> Option<Rgb> {
        let (sin, cos) = self.hue.sin_cos();
        let (a, b) = (self.chroma * cos, self.chroma * sin);
        let long = (self.lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
        let middle = (self.lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
        let short = (self.lightness - 0.089_484_177_5 * a - 1.291_485_548_0 * b).powi(3);
        let shown = |light: f64| {
            let is_there = (-Self::ROUNDING..=1.0 + Self::ROUNDING).contains(&light);
            let value = if light <= 0.003_130_8 { 12.92 * light } else { 1.055 * light.powf(1.0 / 2.4) - 0.055 };
            is_there.then(|| part(255.0 * value))
        };
        Some(Rgb {
            red: shown(4.076_741_662_1 * long - 3.307_711_591_3 * middle + 0.230_969_929_2 * short)?,
            green: shown(-1.268_438_004_6 * long + 2.609_757_401_1 * middle - 0.341_319_396_5 * short)?,
            blue: shown(-0.004_196_086_3 * long - 0.703_418_614_7 * middle + 1.707_614_701_0 * short)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn contrast_is_what_wcag_says() {
        assert!((contrast(WHITE, BLACK) - 21.0).abs() < 1e-9);
        assert!((contrast(WHITE, WHITE) - 1.0).abs() < 1e-9);
        // The grey that just passes on white: https://webaim.org/resources/contrastchecker/
        assert!((contrast(rgb(0x76_7676), WHITE) - 4.54).abs() < 0.01);
    }

    #[test]
    fn a_good_colour_stays_what_it_is() {
        assert_eq!(deepened(rgb(0x12_3456), |_| true), rgb(0x12_3456));
        assert_eq!(mixed_until(rgb(0x12_3456), WHITE, |_| true), rgb(0x12_3456));
        assert_eq!(deepened(rgb(0x12_3456), |_| false), BLACK);
        assert_eq!(mixed_until(rgb(0x12_3456), WHITE, |_| false), WHITE);
    }

    proptest! {
        #[test]
        fn a_colour_survives_the_way_there_and_back(red: u8, green: u8, blue: u8) {
            let colour = Rgb { red, green, blue };
            let back = Oklch::of(colour).to_rgb();
            let is_same = back.is_some_and(|back| {
                [(back.red, red), (back.green, green), (back.blue, blue)].iter().all(|(one, other)| one.abs_diff(*other) <= 1)
            });
            prop_assert!(is_same);
        }
    }
}
