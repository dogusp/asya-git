//! What a branch asks for: branch permissions. They are told only to administrators of the repository.

use asya_for_git_model::{BranchName, Failure, RemoteRepository, Rules};
use serde::Deserialize;

use super::{DataCenter, User};
use crate::{
    api::if_told,
    glob,
    reading::{Each, branch_text, found},
};

#[derive(Deserialize)]
struct Restriction {
    #[serde(rename = "type")]
    kind: String,
    matcher: Matcher,
    /// Who is excepted.
    #[serde(default)]
    users: Each<User>,
    #[serde(default)]
    groups: Each<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Matcher {
    id: String,
    display_id: Option<String>,
    #[serde(rename = "type")]
    kind: MatcherKind,
}

#[derive(Deserialize)]
struct MatcherKind {
    id: String,
}

impl DataCenter {
    pub(super) async fn rules_of(&self, repository: &RemoteRepository, branch: &BranchName) -> Result<Rules, Failure> {
        let name = branch_text(branch)?;
        let (project, slug) = found(repository.key.split_once('/'))?;
        let path = ["branch-permissions", "latest", "projects", project, "repos", slug, "restrictions"];
        let restrictions = if_told(self.all::<Restriction>(self.api.url(&path, &[("limit", "100")]), 5).await)?;
        // A list there always is, so a refusal is no "none".
        let is_partial = restrictions.as_ref().is_none_or(|restrictions| restrictions.is_partial);
        let mut all = Rules { is_partial, ..Rules::default() };
        for restriction in &restrictions.unwrap_or_default().items {
            let matcher = &restriction.matcher;
            match matcher.kind.id.as_str() {
                "ANY_REF" => {}
                "BRANCH" if matcher.id.strip_prefix("refs/heads/").unwrap_or(&matcher.id) == name => {}
                "PATTERN" if glob::of_paths(&matcher.id, name) => {}
                // Which branches these are is set up in the branching model.
                "MODEL_BRANCH" | "MODEL_CATEGORY" => {
                    let kind = matcher.display_id.as_deref().unwrap_or(&matcher.id);
                    all.is_partial = true;
                    all.others.push(format!("Branches of the type `{kind}` have rules of their own."));
                    continue;
                }
                "BRANCH" | "PATTERN" => continue,
                // Which ones this fits, nobody here knows.
                _ => {
                    all.is_partial = true;
                    continue;
                }
            }
            self.add(&mut all, restriction);
        }
        all.others.sort();
        all.others.dedup();
        Ok(all)
    }

    fn add(&self, all: &mut Rules, restriction: &Restriction) {
        let me = &self.api.account.id.user;
        if restriction.users.0.iter().any(|user| user.id.is_some_and(|id| id.to_string() == *me)) {
            return;
        }
        let is_for_groups = !restriction.groups.0.is_empty();
        match restriction.kind.as_str() {
            // Who is in a group is not told.
            "read-only" | "pull-request-only" if is_for_groups => {
                all.is_partial = true;
                all.others.push("Only some groups can push to this branch.".to_owned());
            }
            "read-only" => all.protected = true,
            "pull-request-only" => {
                all.protected = true;
                all.needs_pull_request = true;
            }
            "fast-forward-only" if is_for_groups => all.is_partial = true,
            "fast-forward-only" => all.no_force_push = true,
            // `no-deletes`, `no-creates`, and what comes one day.
            _ => {}
        }
    }
}
