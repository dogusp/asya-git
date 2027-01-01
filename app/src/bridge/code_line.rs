//! `CodeLine`: a line of code with coloured parts, as plain text. Qt's `Text` has such parts only in rich text, which text from a repository never
//! is, so `shims/code_line.cpp` lays it out.

use core::pin::Pin;

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QString, QVariant};

#[allow(clippy::float_cmp, reason = "what cxx-qt makes: a property that is set to the same value is not told again")]
#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        /// Any value.
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qpainter.h");
        /// Draws.
        type QPainter = cxx_qt_lib::QPainter;
        include!(<QtQuick/QQuickPaintedItem>);
        /// Qt's base of what draws itself.
        type QQuickPaintedItem;
    }

    #[namespace = "asyaforgit"]
    unsafe extern "C++" {
        include!("asya-for-git/shims/code_line.h");

        #[cxx_name = "paintCode"]
        #[allow(clippy::too_many_arguments)]
        fn paint_code(
            painter: Pin<&mut QPainter>,
            text: &QString,
            runs: &QVariant,
            palette: &QString,
            family: &QString,
            pixels: i32,
            line_height: f64,
            room: f64,
            wraps: bool,
            offset: f64,
            from: i32,
            to: i32,
        );

        #[cxx_name = "codeHeight"]
        fn code_height(text: &QString, family: &QString, pixels: i32, line_height: f64, room: f64, wraps: bool) -> f64;

        #[cxx_name = "codePosition"]
        #[allow(clippy::too_many_arguments)]
        fn code_position(text: &QString, family: &QString, pixels: i32, line_height: f64, room: f64, wraps: bool, x: f64, y: f64) -> i32;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[base = QQuickPaintedItem]
        #[qml_element]
        #[qproperty(QString, text)]
        #[qproperty(QVariant, runs)]
        #[qproperty(QString, colours)]
        #[qproperty(QString, family)]
        #[qproperty(i32, pixels)]
        #[qproperty(f64, line_height)]
        #[qproperty(f64, room)]
        #[qproperty(bool, wraps)]
        #[qproperty(f64, offset)]
        #[qproperty(i32, from)]
        #[qproperty(i32, to)]
        type CodeLine = super::CodeLineRust;

        /// The place in the text that is nearest to a point of the item.
        #[qinvokable]
        fn position_at(self: &CodeLine, x: f64, y: f64) -> i32;
    }

    unsafe extern "RustQt" {
        #[inherit]
        fn update(self: Pin<&mut CodeLine>);

        #[inherit]
        #[cxx_name = "setImplicitHeight"]
        fn set_implicit_height(self: Pin<&mut CodeLine>, height: f64);

        #[cxx_override]
        unsafe fn paint(self: Pin<&mut CodeLine>, painter: *mut QPainter);
    }

    impl cxx_qt::Initialize for CodeLine {}
}

/// Behind [`qobject::CodeLine`].
#[derive(Default)]
pub struct CodeLineRust {
    text: QString,
    runs: QVariant,
    colours: QString,
    family: QString,
    pixels: i32,
    line_height: f64,
    /// How wide the text may be.
    room: f64,
    wraps: bool,
    offset: f64,
    from: i32,
    to: i32,
}

impl qobject::CodeLine {
    fn measure(mut self: Pin<&mut Self>) {
        let line = self.rust();
        let height = qobject::code_height(&line.text, &line.family, line.pixels, line.line_height, line.room, line.wraps);
        self.as_mut().set_implicit_height(height);
        self.update();
    }

    fn position_at(&self, x: f64, y: f64) -> i32 {
        let line = self.rust();
        let x = if line.wraps { x } else { x + line.offset };
        qobject::code_position(&line.text, &line.family, line.pixels, line.line_height, line.room, line.wraps, x, y)
    }

    /// Qt calls it while the thread of this object waits.
    ///
    /// # Safety
    /// `painter` is null or lives as long as the call.
    unsafe fn paint(self: Pin<&mut Self>, painter: *mut qobject::QPainter) {
        // SAFETY: as above, and nobody else has it meanwhile.
        let Some(painter) = (unsafe { painter.as_mut() }) else { return };
        // SAFETY: it is not moved: the reference goes straight back to C++.
        let painter = unsafe { Pin::new_unchecked(painter) };
        let line = self.rust();
        qobject::paint_code(
            painter,
            &line.text,
            &line.runs,
            &line.colours,
            &line.family,
            line.pixels,
            line.line_height,
            line.room,
            line.wraps,
            line.offset,
            line.from,
            line.to,
        );
    }
}

impl cxx_qt::Initialize for qobject::CodeLine {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().on_text_changed(Self::measure).release();
        self.as_mut().on_family_changed(Self::measure).release();
        self.as_mut().on_pixels_changed(Self::measure).release();
        self.as_mut().on_line_height_changed(Self::measure).release();
        self.as_mut().on_room_changed(Self::measure).release();
        self.as_mut().on_wraps_changed(Self::measure).release();
        self.as_mut().on_runs_changed(Self::update).release();
        self.as_mut().on_colours_changed(Self::update).release();
        self.as_mut().on_offset_changed(Self::update).release();
        self.as_mut().on_from_changed(Self::update).release();
        self.on_to_changed(Self::update).release();
    }
}
