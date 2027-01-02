use asya_for_git_model::{BranchName, Host, ObjectId, RemoteAddress, ServiceKind, TagName};
use serde_json::json;

use super::*;

fn read(value: Value) -> Option<(State, Vec<String>)> {
    let Value::Object(fields) = value else { panic!("no object") };
    State::read(fields)
}

fn again(state: &State) -> State {
    read(serde_json::to_value(state).unwrap()).unwrap().0
}

fn tag(name: &str) -> TagName {
    TagName::new(name).unwrap()
}

/// The id that is this digit forty times.
fn at(digit: &str) -> ObjectId {
    ObjectId::parse(&digit.repeat(40)).unwrap()
}

fn waiting(repository: &SavedRepository) -> Vec<(String, ObjectId)> {
    repository.new_tags().map(|tag| (tag.name.to_string(), tag.id.clone())).collect()
}

fn account(user: &str) -> Account {
    Account {
        id: AccountId { service: ServiceKind::GitLab, host: Host::parse("git.harbour.example").unwrap(), user: user.into() },
        login: "mara".into(),
        name: "Mara".into(),
        emails: vec!["mara@boats.example".into()],
        avatar: None,
    }
}

#[test]
fn all_that_is_remembered_comes_back() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/home/mara/Git/harbour"));
    state.put_account(account("7"));
    assert!(state.open_repository(id, Moment::now()));
    assert!(state.tell_once("checks 12 failed"));
    state.window.corner = Some((-20, 40));
    state.panes.sidebar = 333;
    let repository = state.repository_mut(id).unwrap();
    repository.alias = Some("Boats".into());
    repository.account = Some(account("7").id.into());
    repository.main_worktree = Some("/home/mara/Git/harbour".into());
    repository.last_worktree = Some("/home/mara/Git/harbour-fix".into());
    repository.give_trust("abc", Moment::now());
    repository.fetched = Some(Moment::now());
    repository.remote = Some(RemoteAddress::parse("git@git.harbour.example:mara/harbour.git").unwrap());
    repository.folder_remotes = true;
    repository.missing = true;
    repository.set_fork_use(Some(ForkUse::Own));
    repository.use_branch(BranchName::new(b"old/\xff".to_vec()).unwrap());
    repository
        .keep_draft(Path::new("/home/mara/Git/harbour"), Draft::new("Longer bow", "It was short.", vec!["Ada <ada@boats.example>".into()]));
    assert_eq!(again(&state), state);
}

#[test]
fn a_number_is_never_used_twice() {
    let mut state = State::default();
    let first = state.add_repository(Path::new("/a"));
    assert_eq!(state.add_repository(Path::new("/a")), first);
    assert!(state.remove_repository(first).is_some() && state.remove_repository(first).is_none());
    let mut state = again(&state);
    assert_ne!(state.add_repository(Path::new("/a")), first);
}

#[test]
fn numbers_in_a_changed_file_are_put_right() {
    let repositories =
        json!([{ "id": 4, "folder": "/a" }, { "id": 4, "folder": "/b" }, { "id": 9, "folder": 1 }, { "id": u64::MAX, "folder": "/c" }]);
    let (mut state, strange) = read(json!({ "next_repository": 2, "repositories": repositories, "last_opened": 77 })).unwrap();
    assert_eq!(strange, ["repositories (2)"]);
    let ids: Vec<_> = state.repositories().iter().map(|repository| repository.id().0).collect();
    assert_eq!(ids, [4, 10]);
    assert_eq!(state.add_repository(Path::new("/d")), RepositoryId(11));
    assert_eq!(state.last_opened(), None);
    let (mut state, _) = read(json!({ "next_repository": u64::MAX })).unwrap();
    assert_eq!(state.add_repository(Path::new("/d")), RepositoryId(1));
}

#[test]
fn the_highest_number_is_followed_by_one_that_can_be_read() {
    let repositories = json!([{ "id": HIGHEST, "folder": "/a" }, { "id": 1, "folder": "/b" }, { "id": 2, "folder": 7 }]);
    let (mut state, _) = read(json!({ "repositories": repositories })).unwrap();
    assert_eq!(state.add_repository(Path::new("/c")), RepositoryId(3));
    assert_eq!(state.add_repository(Path::new("/d")), RepositoryId(4));
    assert_eq!(again(&state).repositories().len(), 4);
}

#[test]
fn the_address_of_a_remote_is_kept_without_what_opens_it() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    state.repository_mut(id).unwrap().remote =
        Some(RemoteAddress::parse("https://mara:hunter2@git.harbour.example/mara/harbour.git").unwrap());
    let text = serde_json::to_string(&state).unwrap();
    assert!(text.contains("https://git.harbour.example/mara/harbour.git") && !text.contains("hunter2"), "{text}");
}

#[test]
fn a_repository_of_an_older_file_has_no_address_and_reaches_no_folder() {
    // Nor does one whose address can't be read, and it stays in the list.
    for entry in [
        json!({ "id": 1, "folder": "/a" }),
        json!({ "id": 1, "folder": "/a", "remote": "ext::sh -c x" }),
        json!({ "id": 1, "folder": "/a", "remote": 7 }),
    ] {
        let (state, strange) = read(json!({ "repositories": [entry] })).unwrap();
        assert!(strange.is_empty());
        let repository = state.repository(RepositoryId(1)).unwrap();
        assert_eq!((&repository.remote, repository.folder_remotes), (&None, false));
    }
}

#[test]
fn a_fork_has_one_use() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    assert_eq!(state.repository(id).unwrap().fork_use(), None);
    for choice in [Some(ForkUse::Parent), Some(ForkUse::Own), None] {
        state.repository_mut(id).unwrap().set_fork_use(choice);
        assert_eq!(again(&state).repository(id).unwrap().fork_use(), choice);
    }
}

#[test]
fn a_use_of_a_fork_that_nobody_knows_comes_back() {
    for unknown in [json!("mirror"), json!({ "secret": [1] })] {
        let (state, strange) = read(json!({ "repositories": [{ "id": 1, "folder": "/a", "fork": unknown }] })).unwrap();
        assert!(strange.is_empty());
        assert_eq!(state.repositories()[0].fork_use(), None);
        assert!(!format!("{state:?}").contains("secret"));
        assert_eq!(serde_json::to_value(&state).unwrap()["repositories"][0]["fork"], unknown);
    }
}

#[test]
fn a_repository_that_goes_takes_its_traces_along() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    state.open_repository(id, Moment::now());
    assert_eq!(state.last_opened(), Some(id));
    state.remove_repository(id);
    assert_eq!((state.last_opened(), state.repository(id)), (None, None));
    assert!(!state.open_repository(id, Moment::now()));
}

#[test]
fn an_account_is_there_once() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    state.put_account(account("7"));
    state.put_account(account("8"));
    state.put_account(Account { name: "Mara B.".into(), ..account("7") });
    let names: Vec<_> = state.accounts().iter().map(|saved| saved.account.name.as_str()).collect();
    assert_eq!(names, ["Mara B.", "Mara"]);
    state.repository_mut(id).unwrap().account = Some(account("7").id.into());
    state.remove_account(&account("7").id);
    assert_eq!(state.accounts().len(), 1);
    assert_eq!(state.repository(id).unwrap().account, None);
}

#[test]
fn trust_is_for_one_list() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    assert!(!repository.trusts(""));
    repository.give_trust("abc", Moment::now());
    assert!(repository.trusts("abc") && !repository.trusts("abd"));
    repository.withdraw_trust();
    assert!(!repository.trusts("abc"));
}

#[test]
fn the_branch_used_last_is_the_first() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    let name = |number: usize| BranchName::new(format!("b{number}")).unwrap();
    (0..30).chain([25]).for_each(|number| repository.use_branch(name(number)));
    assert_eq!(repository.recent_branches().len(), 20);
    assert_eq!(repository.recent_branches()[..3], [name(25), name(29), name(28)]);
    repository.forget_branch(&name(25));
    assert_eq!(repository.recent_branches()[0], name(29));
}

#[test]
fn a_new_tag_is_remembered_until_it_was_sent() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    for (name, digit) in [("v1", "1"), ("v2", "2"), ("v1", "4"), ("v3", "3")] {
        repository.note_tag(tag(name), at(digit));
    }
    assert_eq!(waiting(repository), [("v2".to_owned(), at("2")), ("v1".to_owned(), at("4")), ("v3".to_owned(), at("3"))]);
    repository.forget_tags(&[tag("v1"), tag("v3"), tag("other")]);
    assert_eq!(waiting(again(&state).repository(id).unwrap()), [("v2".to_owned(), at("2"))]);
}

#[test]
fn a_new_tag_that_is_another_one_now_is_forgotten() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    repository.note_tag(tag("v1"), at("1"));
    repository.note_tag(tag("v2"), at("2"));
    repository.forget_other_tags(|new| new.id == at("2"));
    assert_eq!(waiting(repository), [("v2".to_owned(), at("2"))]);
}

#[test]
fn a_deleted_new_tag_waits_again_when_it_is_back() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    repository.note_tag(tag("v1"), at("1"));
    repository.tag_deleted(&tag("v1"));
    // Neither sending the others nor finding it gone makes it forget what can come back.
    repository.forget_tags(&[tag("v1")]);
    repository.forget_other_tags(|_| false);
    let mut state = again(&state);
    let repository = state.repository_mut(id).unwrap();
    assert!(waiting(repository).is_empty() && repository.remembers_tags());
    repository.look_at_tags(|new| new.id == at("1"));
    assert_eq!(waiting(repository), [("v1".to_owned(), at("1"))]);
    repository.look_at_tags(|_| false);
    assert!(waiting(repository).is_empty(), "the deletion was done once more");

    for number in 0..30 {
        let name = tag(&format!("old-{number}"));
        repository.note_tag(name.clone(), at("5"));
        repository.tag_deleted(&name);
    }
    repository.look_at_tags(|_| true);
    let names: Vec<_> = waiting(repository).into_iter().map(|(name, _)| name).collect();
    assert_eq!((names.len(), names[0].as_str(), names[19].as_str()), (20, "old-10", "old-29"), "the oldest are forgotten");
}

#[test]
fn the_new_tags_of_an_older_or_damaged_file_load() {
    let good = json!({ "name": "v1", "id": "1".repeat(40) });
    for (written, wait) in [
        (json!({ "id": 1, "folder": "/a" }), 0),
        (
            json!({ "id": 1, "folder": "/a", "new_tags": [good, "v2", { "name": "v3", "id": "1234" }, { "name": "--all", "id": "1".repeat(40) }] }),
            1,
        ),
    ] {
        let (state, strange) = read(json!({ "repositories": [written] })).unwrap();
        assert!(strange.is_empty());
        assert_eq!(waiting(state.repository(RepositoryId(1)).unwrap()).len(), wait);
    }
}

#[test]
fn every_worktree_has_its_own_message() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    let repository = state.repository_mut(id).unwrap();
    repository.keep_draft(Path::new("/a"), Draft::new("One", "", vec![]));
    repository.keep_draft(Path::new("/a-fix"), Draft::new("Two", "", vec![]));
    repository.keep_draft(Path::new("/a"), Draft::new("One more", "", vec![]));
    assert_eq!(repository.draft(Path::new("/a")).unwrap().summary, "One more");
    assert_eq!(repository.draft(Path::new("/a-fix")).unwrap().summary, "Two");
    repository.keep_draft(Path::new("/a"), Draft::new("", "", vec![]));
    assert_eq!(repository.draft(Path::new("/a")), None);
    repository.keep_draft(Path::new("/b"), Draft::new("", "", vec![]));
    assert_eq!(repository.draft(Path::new("/b")), None);
}

#[test]
fn what_was_told_is_not_told_again() {
    let mut state = State::default();
    assert!(state.tell_once("a") && !state.tell_once("a"));
    (0..TOLD_MOST).for_each(|number| assert!(state.tell_once(&number.to_string())));
    assert_eq!(state.told.len(), TOLD_MOST);
    assert!(state.tell_once("a"));
}

#[test]
fn unknown_fields_come_back_on_every_level() {
    let id = json!({ "service": "bitbucket", "host": "bitbucket.example", "user": "7", "tenant": 3 });
    let account = json!({ "id": id, "login": "mara", "name": "Mara", "emails": [], "avatar": null, "plan": { "seats": 2 } });
    let draft = json!({ "worktree": "/a", "summary": "One", "description": "", "co_authors": [], "mood": "calm" });
    let value = json!({
        "tide": 1.5,
        "accounts": [account],
        "window": { "width": 900, "screen": "left" },
        "panes": { "footer": 12 },
        "repositories": [{
            "id": 1, "folder": "/a", "account": id, "colour": "blue", "drafts": [draft],
            "trust": { "hash": "abc", "given": 5, "by": "mara" },
        }],
    });
    let (mut state, strange) = read(value).unwrap();
    assert!(strange.is_empty());
    state.put_account(state.accounts()[0].account.clone());
    let repository = state.repository_mut(RepositoryId(1)).unwrap();
    repository.keep_draft(Path::new("/a"), Draft::new("One", "", vec![]));
    let written = serde_json::to_value(&state).unwrap();
    assert_eq!(written["tide"], 1.5);
    assert_eq!(written["accounts"], json!([account]));
    assert_eq!((&written["window"]["screen"], &written["panes"]["footer"]), (&json!("left"), &json!(12)));
    let repository = &written["repositories"][0];
    assert_eq!((&repository["account"], &repository["drafts"], &repository["colour"]), (&id, &json!([draft]), &json!("blue")));
    assert_eq!(repository["trust"]["by"], "mara");
}

#[test]
fn a_state_of_another_form_is_damaged() {
    assert!(read(json!({ "repositories": 5 })).is_none());
    assert!(read(json!({ "window": [] })).is_none());
}

#[test]
fn a_log_gets_no_typed_text() {
    let mut state = State::default();
    let id = state.add_repository(Path::new("/a"));
    state.repository_mut(id).unwrap().keep_draft(Path::new("/a"), Draft::new("Secret plan", "Hidden", vec![]));
    let log = format!("{state:?}");
    assert!(!log.contains("Secret") && !log.contains("Hidden"), "{log}");
}
