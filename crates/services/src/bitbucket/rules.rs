//! What a branch asks for. Bitbucket tells it only to administrators of the repository.

use asya_for_git_model::{BranchName, Failure, RemoteRepository, Rules};
use serde::Deserialize;

use super::{Bitbucket, User};
use crate::{
    api::{Ask, if_told},
    glob,
    reading::{Each, branch_text},
};

#[derive(Deserialize)]
struct Restriction {
    kind: String,
    branch_match_kind: Option<String>,
    branch_type: Option<String>,
    pattern: Option<String>,
    /// Who is excepted.
    #[serde(default)]
    users: Each<User>,
    #[serde(default)]
    groups: Each<serde_json::Value>,
}

/// Which branches are of which type.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Model {
    branch_types: Each<Type>,
    development: Option<super::Named>,
    production: Option<super::Named>,
}

#[derive(Deserialize)]
struct Type {
    kind: String,
    prefix: String,
}

impl Model {
    fn has(&self, kind: &str, branch: &str) -> bool {
        let is = |named: &Option<super::Named>| named.as_ref().and_then(|named| named.name.as_deref()) == Some(branch);
        match kind {
            "development" => is(&self.development),
            "production" => is(&self.production),
            _ => self.branch_types.0.iter().any(|it| it.kind == kind && !it.prefix.is_empty() && branch.starts_with(&it.prefix)),
        }
    }
}

impl Bitbucket {
    pub(super) async fn rules_of(&self, repository: &RemoteRepository, branch: &BranchName) -> Result<Rules, Failure> {
        let name = branch_text(branch)?;
        let mut all = Rules { needs_signature: self.one(&repository.key).await?.enforced_signed_commits == Some(true), ..Rules::default() };
        let url = self.repo_url(&repository.key, &["branch-restrictions"], &[("pagelen", "100")])?;
        let Some(restrictions) = if_told(self.all::<Restriction>(url, 5).await)? else {
            // A list there always is, so this is no "none".
            return Ok(Rules { is_partial: true, ..all });
        };
        all.is_partial = restrictions.is_partial;
        let restrictions = restrictions.items;
        let by_model = |it: &Restriction| it.branch_match_kind.as_deref() == Some("branching_model");
        let model = if restrictions.iter().any(by_model) {
            let ask = Ask::get(self.repo_url(&repository.key, &["effective-branching-model"], &[])?);
            let model = if_told(self.api.json::<Model>(ask).await)?;
            all.is_partial |= model.is_none();
            model.unwrap_or_default()
        } else {
            Model::default()
        };
        for restriction in &restrictions {
            let is_meant = if by_model(restriction) {
                restriction.branch_type.as_deref().is_some_and(|kind| model.has(kind, name))
            } else {
                restriction.pattern.as_deref().is_some_and(|pattern| glob::simple(pattern, name))
            };
            if is_meant {
                self.add(&mut all, restriction);
            }
        }
        all.others.sort();
        all.others.dedup();
        Ok(all)
    }

    fn add(&self, all: &mut Rules, restriction: &Restriction) {
        match restriction.kind.as_str() {
            "push" => {
                let me = &self.api.account.id.user;
                if restriction.users.0.iter().any(|user| user.uuid.as_ref() == Some(me)) {
                    return;
                }
                if restriction.groups.0.is_empty() {
                    all.protected = true;
                    all.needs_pull_request = true;
                } else {
                    // Who is in a group is not told.
                    all.is_partial = true;
                    all.others.push("Only some groups can push to this branch.".to_owned());
                }
            }
            "force" => all.no_force_push = true,
            // The others are about deleting the branch, or about the merge at Bitbucket.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_branching_model_is_followed() {
        let model: Model = serde_json::from_value(json!({
            "branch_types": [{ "kind": "release", "prefix": "release/" }, { "kind": "feature", "prefix": "" }],
            "development": { "name": "main", "use_mainbranch": true },
            "production": { "name": null, "use_mainbranch": true }
        }))
        .unwrap();
        assert!(model.has("release", "release/1.0") && !model.has("release", "main"));
        assert!(model.has("development", "main") && !model.has("production", "main"));
        assert!(!model.has("feature", "feature/x") && !model.has("something-new", "main"));
    }
}
