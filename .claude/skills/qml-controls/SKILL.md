---
name: qml-controls
description: "Asya for Git's own Qt Quick controls and design tokens: Theme, light and dark, accessibility, keyboard, the diff view. Read before writing any QML."
---

# Our controls and the Theme

The app looks and behaves the same on every system, so it draws its own controls. The visual language is in `docs/DESIGN.md`; its model is
Asya Mail's, written here again and not shared.

## Structure
- `app/qml/Theme.qml`: a singleton with every token. Its modes (`dark`, `highContrast`, `reduceMotion`) come from the Rust core; QML never
  reads a desktop's settings. A test keeps the tokens equal to `docs/DESIGN.md`.
- `app/qml/Controls/`: our controls, from `QtQuick.Templates` or the Basic style with every visual part replaced.
- Views use only `Controls/` and `Theme`; no inline colour, size or duration.

## Every control
- Normal, hover, pressed, focused (a visible ring), disabled, and selected where it applies.
- `Accessible.role` and `Accessible.name`; works by keyboard; pointer targets of at least 32 px.
- Light and dark; text contrast WCAG AA. Motion is short and obeys reduced motion.
- Dialogs, pickers and menus that most starts never open are built when wanted.

## The diff
- A fixed-width bundled font; added and removed lines carry a sign as well as a colour; line numbers can't be selected with the text.
- Lines and hunks are chosen for a commit by mouse and by keyboard, and a screen reader hears whether a line is chosen.
- Bidirectional and invisible characters are made visible, so that code can't look like something it isn't.

## Fonts and icons
Bundled in `app/resources`; icons are SVG, tinted from `Theme`. Anything taken from elsewhere keeps its licence.
