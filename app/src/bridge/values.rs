//! Values for QML, and the base of all list models.

use cxx_qt_lib::{QByteArray, QHash, QHashPair_i32_QByteArray, QMap, QMapPair_QString_QVariant, QString, QStringList, QVariant};

pub(crate) fn text(text: &str) -> QVariant {
    QVariant::from(&QString::from(text))
}

/// An object with these properties.
pub(crate) fn object<'a>(properties: impl IntoIterator<Item = (&'a str, QVariant)>) -> QVariant {
    let mut map = QMap::<QMapPair_QString_QVariant>::default();
    for (name, value) in properties {
        map.insert(QString::from(name), value);
    }
    QVariant::from(&map)
}

pub(crate) fn texts<'a>(texts: impl IntoIterator<Item = &'a str>) -> QStringList {
    texts.into_iter().map(QString::from).collect()
}

/// The number of a model's first role: `Qt::UserRole`.
pub(crate) const FIRST_ROLE: i32 = 256;

pub(crate) fn role_names(roles: &[&str]) -> QHash<QHashPair_i32_QByteArray> {
    let mut names = QHash::<QHashPair_i32_QByteArray>::default();
    for (number, name) in (FIRST_ROLE..).zip(roles) {
        names.insert(number, QByteArray::from(*name));
    }
    names
}

/// The base of a list model. `$object` is an object of a bridge with `#[base = QAbstractListModel]` that declares the functions of Qt as
/// `bridge/shortcuts.rs` does, and has its rows in a field `rows: Vec<$row>`. `$roles` names what a delegate can ask for, and
/// `$cell(&row, role) -> QVariant` answers.
///
/// `show_rows(next)` then shows another list with the fewest changes, by the rows' keys ([`crate::rows`]).
macro_rules! list_model {
    ($object:ty, $row:ty, $roles:expr, $cell:expr) => {
        impl $object {
            fn show_rows(mut self: core::pin::Pin<&mut Self>, next: &[$row]) {
                use $crate::rows::Step;

                let root = cxx_qt_lib::QModelIndex::default();
                let place = |row: usize| i32::try_from(row).unwrap_or(i32::MAX);
                for step in $crate::rows::steps(&self.rows, next) {
                    // SAFETY: each range is not empty and lies within the rows as they are then, and exactly the change that is announced
                    // happens before its end is told.
                    unsafe {
                        match &step {
                            Step::Remove { first, last } => self.as_mut().begin_remove_rows(&root, place(*first), place(*last)),
                            Step::Insert(at, new) => self.as_mut().begin_insert_rows(&root, place(*at), place(at + new.len() - 1)),
                            Step::Move { from, to } => {
                                // Qt counts the place before which the row goes while it is still where it was.
                                let before = if to > from { to + 1 } else { *to };
                                self.as_mut().begin_move_rows(&root, place(*from), place(*from), &root, place(before));
                            }
                            Step::Change(..) => {}
                            Step::Replace(_) => self.as_mut().begin_reset_model(),
                        }
                    }
                    let changed = if let Step::Change(at, new) = &step { Some((*at, at + new.len() - 1)) } else { None };
                    let end: fn(core::pin::Pin<&mut Self>) = match &step {
                        Step::Remove { .. } => Self::end_remove_rows,
                        Step::Insert(..) => Self::end_insert_rows,
                        Step::Move { .. } => Self::end_move_rows,
                        Step::Change(..) => |_| {},
                        Step::Replace(_) => Self::end_reset_model,
                    };
                    step.apply(&mut self.as_mut().rust_mut().rows);
                    end(self.as_mut());
                    if let Some((first, last)) = changed {
                        let (first, last) = (self.index(place(first), 0, &root), self.index(place(last), 0, &root));
                        self.as_mut().data_changed(&first, &last, &cxx_qt_lib::QVector::default());
                    }
                }
            }

            fn data(&self, index: &cxx_qt_lib::QModelIndex, role: i32) -> cxx_qt_lib::QVariant {
                let row = usize::try_from(index.row()).ok().and_then(|row| self.rows.get(row));
                let role = usize::try_from(role - $crate::bridge::values::FIRST_ROLE).ok().and_then(|role| $roles.get(role));
                row.zip(role).map(|(row, role)| $cell(row, *role)).unwrap_or_default()
            }

            fn role_names(&self) -> cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray> {
                $crate::bridge::values::role_names(&$roles)
            }

            fn row_count(&self, parent: &cxx_qt_lib::QModelIndex) -> i32 {
                if parent.is_valid() { 0 } else { i32::try_from(self.rows.len()).unwrap_or(i32::MAX) }
            }
        }
    };
}
pub(crate) use list_model;
