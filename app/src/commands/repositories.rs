//! The commands about repositories as a whole: getting one, the list, and what other programs do with the one that is open.

use super::{CommandId, Handler, Table};
use crate::{
    listed::{self, Outside},
    open,
};

/// Gives them their handlers. Those of the window open what has their name in `WindowBody`.
pub(super) fn add_to(table: &mut Table) {
    for id in [
        CommandId::NewRepository,
        CommandId::AddRepository,
        CommandId::CloneRepository,
        CommandId::Repositories,
        CommandId::OpenOtherEditor,
        CommandId::BringBack,
    ] {
        table.handle(id, Handler::Window);
    }
    let does: [(CommandId, fn()); 4] = [
        (CommandId::RemoveRepository, || with_open(listed::remove_asking)),
        (CommandId::OpenTerminal, || with_open(|id| listed::show_outside(id, Outside::Terminal))),
        (CommandId::ShowInFolder, || with_open(|id| listed::show_outside(id, Outside::Files))),
        (CommandId::OpenEditor, || with_open(|id| listed::show_outside(id, Outside::Editor))),
    ];
    for (id, what) in does {
        table.handle(id, Handler::does(what));
    }
}

fn with_open(what: fn(asya_for_git_model::RepositoryId)) {
    if let Some(repo) = open::repo() {
        what(repo.id());
    }
}
