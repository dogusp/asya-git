//! `Session`: how everything is drawn. `Theme.qml` takes it from here, and nothing else asks the desktop or the settings for it.

use core::pin::Pin;

use asya_for_git_system::appearance::Rgb;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QColor, QString};

use crate::{
    desk::{self, News},
    look::Look,
    system::{System, TRASH},
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qcolor.h");
        /// A colour.
        type QColor = cxx_qt_lib::QColor;
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(bool, dark, READ, NOTIFY = look_changed)]
        #[qproperty(bool, high_contrast, READ, NOTIFY = look_changed)]
        #[qproperty(bool, reduce_motion, READ, NOTIFY = look_changed)]
        #[qproperty(f64, text_scale, READ, NOTIFY = look_changed)]
        #[qproperty(QString, system, READ, CONSTANT)]
        #[qproperty(QString, trash, READ, CONSTANT)]
        #[qproperty(QColor, accent, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, accent_hover, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, accent_fill, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, accent_fill_hover, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, accent_fill_press, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, accent_on, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, control_on, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, selection, READ, NOTIFY = look_changed)]
        #[qproperty(bool, contrast_theme, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_window, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_window_text, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_highlight, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_highlight_text, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_hotlight, READ, NOTIFY = look_changed)]
        #[qproperty(QColor, contrast_gray_text, READ, NOTIFY = look_changed)]
        type Session = super::SessionRust;

        /// Something of it is another than before.
        #[qsignal]
        fn look_changed(self: Pin<&mut Session>);
    }

    impl cxx_qt::Threading for Session {}
    impl cxx_qt::Initialize for Session {}
}

/// Behind [`qobject::Session`].
#[allow(clippy::struct_excessive_bools, reason = "each is a property of the object")]
pub struct SessionRust {
    look: Look,
    dark: bool,
    high_contrast: bool,
    reduce_motion: bool,
    text_scale: f64,
    system: QString,
    /// What the system calls where deleted files go.
    trash: QString,
    accent: QColor,
    accent_hover: QColor,
    accent_fill: QColor,
    accent_fill_hover: QColor,
    accent_fill_press: QColor,
    accent_on: QColor,
    control_on: QColor,
    selection: QColor,
    contrast_theme: bool,
    contrast_window: QColor,
    contrast_window_text: QColor,
    contrast_highlight: QColor,
    contrast_highlight_text: QColor,
    contrast_hotlight: QColor,
    contrast_gray_text: QColor,
}

fn colour(colour: Rgb) -> QColor {
    QColor::from_rgb(colour.red.into(), colour.green.into(), colour.blue.into())
}

impl From<Look> for SessionRust {
    fn from(look: Look) -> Self {
        let accent = look.accent;
        let theme = look.contrast_theme;
        // Without a contrast theme `Theme.qml` does not look at these.
        let of_theme = |part: Option<Rgb>| part.map_or_else(QColor::default, colour);
        Self {
            look,
            dark: look.dark,
            high_contrast: look.high_contrast,
            reduce_motion: look.reduce_motion,
            text_scale: look.text_scale,
            system: QString::from(System::HERE.name()),
            trash: QString::from(TRASH),
            accent: colour(accent.accent),
            accent_hover: colour(accent.accent_hover),
            accent_fill: colour(accent.accent_fill),
            accent_fill_hover: colour(accent.accent_fill_hover),
            accent_fill_press: colour(accent.accent_fill_press),
            accent_on: colour(accent.accent_on),
            control_on: colour(accent.control_on),
            selection: colour(accent.selection),
            contrast_theme: theme.is_some(),
            contrast_window: of_theme(theme.map(|theme| theme.window)),
            contrast_window_text: of_theme(theme.map(|theme| theme.text)),
            contrast_highlight: of_theme(theme.map(|theme| theme.selection)),
            contrast_highlight_text: of_theme(theme.map(|theme| theme.selected_text)),
            contrast_hotlight: of_theme(theme.map(|theme| theme.link)),
            contrast_gray_text: of_theme(theme.map(|theme| theme.disabled)),
        }
    }
}

impl Default for SessionRust {
    fn default() -> Self {
        now().into()
    }
}

fn now() -> Look {
    Look::of(desk::system_look(), &desk::settings())
}

impl cxx_qt::Initialize for qobject::Session {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            if news == News::Look {
                object.look_again();
            }
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
    }
}

impl qobject::Session {
    fn look_again(mut self: Pin<&mut Self>) {
        let look = now();
        if look != self.look {
            *self.as_mut().rust_mut() = look.into();
            self.look_changed();
        }
    }
}
