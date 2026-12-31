//! Who is signed in. The tokens are in the system's credential store and never here.

use asya_for_git_model::{Account, AccountId, Host, ServiceKind};
use serde::{Deserialize, Serialize};

use crate::kept::Other;

/// An account that is signed in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "AccountFields", into = "AccountFields")]
pub struct SavedAccount {
    /// Who it is.
    pub account: Account,
    other: Other,
    id_other: Other,
}

impl From<Account> for SavedAccount {
    fn from(account: Account) -> Self {
        Self { account, other: Other::default(), id_other: Other::default() }
    }
}

/// The account that a repository uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "IdFields", into = "IdFields")]
pub struct AccountChoice {
    /// Which one.
    pub id: AccountId,
    other: Other,
}

impl From<AccountId> for AccountChoice {
    fn from(id: AccountId) -> Self {
        Self { id, other: Other::default() }
    }
}

/// An account as it stands in the file. The types of `model` keep no fields they don't know, so they are written down here.
#[derive(Serialize, Deserialize)]
struct AccountFields {
    id: IdFields,
    login: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    emails: Vec<String>,
    #[serde(default)]
    avatar: Option<String>,
    #[serde(flatten)]
    other: Other,
}

#[derive(Serialize, Deserialize)]
struct IdFields {
    service: ServiceKind,
    host: Host,
    user: String,
    #[serde(flatten)]
    other: Other,
}

impl From<AccountFields> for SavedAccount {
    fn from(fields: AccountFields) -> Self {
        let AccountFields { id, login, name, emails, avatar, other } = fields;
        let AccountChoice { id, other: id_other } = id.into();
        Self { account: Account { id, login, name, emails, avatar }, other, id_other }
    }
}

impl From<SavedAccount> for AccountFields {
    fn from(saved: SavedAccount) -> Self {
        let Account { id, login, name, emails, avatar } = saved.account;
        Self { id: AccountChoice { id, other: saved.id_other }.into(), login, name, emails, avatar, other: saved.other }
    }
}

impl From<IdFields> for AccountChoice {
    fn from(fields: IdFields) -> Self {
        let IdFields { service, host, user, other } = fields;
        Self { id: AccountId { service, host, user }, other }
    }
}

impl From<AccountChoice> for IdFields {
    fn from(choice: AccountChoice) -> Self {
        let AccountId { service, host, user } = choice.id;
        Self { service, host, user, other: choice.other }
    }
}
