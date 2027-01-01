//! What a branch asks for: its protection, and the push rules of the paid editions.

use asya_for_git_model::{BranchName, Failure, RemoteRepository, Rules};
use serde::Deserialize;
use serde_json::Value;

use super::GitLab;
use crate::{
    api::{Ask, if_shown, if_told},
    glob,
    reading::{branch_text, unread},
};

#[derive(Deserialize)]
struct Branch {
    #[serde(default)]
    protected: bool,
    can_push: Option<bool>,
}

/// A protected branch, or a pattern of them.
#[derive(Deserialize)]
struct Protection {
    name: String,
    #[serde(default)]
    push_access_levels: Vec<Level>,
    #[serde(default)]
    allow_force_push: bool,
}

#[derive(Deserialize)]
struct Level {
    #[allow(clippy::struct_field_names, reason = "it is the name at the service")]
    access_level: Option<u64>,
    user_id: Option<u64>,
    group_id: Option<u64>,
    deploy_key_id: Option<u64>,
}

impl Level {
    /// 0 is "No access". Beside a user, a group or a key the number says nothing.
    fn is_nobody(&self) -> bool {
        self.access_level == Some(0) && self.user_id.is_none() && self.group_id.is_none() && self.deploy_key_id.is_none()
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct PushRule {
    author_email_regex: Option<String>,
    branch_name_regex: Option<String>,
    commit_message_regex: Option<String>,
    commit_message_negative_regex: Option<String>,
    file_name_regex: Option<String>,
    max_file_size: Option<u64>,
    member_check: Option<bool>,
    prevent_secrets: Option<bool>,
    reject_unsigned_commits: Option<bool>,
    reject_non_dco_commits: Option<bool>,
    commit_committer_check: Option<bool>,
    commit_committer_name_check: Option<bool>,
}

impl GitLab {
    pub(super) async fn rules_of(&self, repository: &RemoteRepository, branch: &BranchName) -> Result<Rules, Failure> {
        let name = branch_text(branch)?;
        let url = |rest: &[&str], query: &[(&str, &str)]| self.project_url(&repository.key, rest, query);
        let mut all = Rules::default();
        // It says whether this account may push. A branch that isn't there yet has no answer, but a pattern may be waiting for it.
        let own: Option<Branch> =
            if_shown(self.api.json(Ask::get(url(&["repository", "branches", name], &[]))).await, &mut all.is_partial)?;
        let patterns = if_told(self.api.whole_list::<Protection>(url(&["protected_branches"], &[("per_page", "100")]), 5).await)?;
        // A list there always is, though it may be empty.
        all.is_partial |= patterns.as_ref().is_none_or(|patterns| patterns.is_partial);
        // docs.gitlab.com/user/project/repository/branches/protected: where several fit, the most permissive one counts.
        let fitting: Vec<Protection> = patterns.unwrap_or_default().items.into_iter().filter(|it| glob::simple(&it.name, name)).collect();
        let is_for_nobody = !fitting.is_empty()
            && fitting.iter().all(|it| !it.push_access_levels.is_empty() && it.push_access_levels.iter().all(Level::is_nobody));
        let is_protected = !fitting.is_empty() || own.as_ref().is_some_and(|own| own.protected);
        let may_not_push = own.is_some_and(|own| own.protected && own.can_push == Some(false));
        all.protected = is_for_nobody || may_not_push;
        // The way that is left.
        all.needs_pull_request = all.protected;
        all.no_force_push = is_protected && !fitting.iter().any(|it| it.allow_force_push);
        // Where push rules were never set this is `null`, or the word as a text; on a free server 404. Only maintainers may read them.
        let rule = if_shown(self.api.json::<Value>(Ask::get(url(&["push_rule"], &[]))).await, &mut all.is_partial)?;
        if let Some(rule) = rule.filter(|rule| !rule.is_null() && rule.as_str() != Some("null")) {
            match serde_json::from_value::<PushRule>(rule).inspect_err(unread) {
                Ok(rule) => {
                    all.needs_signature = rule.reject_unsigned_commits == Some(true);
                    all.others = words(&rule);
                }
                Err(_) => all.is_partial = true,
            }
        }
        Ok(all)
    }
}

fn words(rule: &PushRule) -> Vec<String> {
    let mut all = Vec::new();
    for (pattern, before) in [
        (&rule.commit_message_regex, "The commit message must match"),
        (&rule.commit_message_negative_regex, "The commit message must not match"),
        (&rule.branch_name_regex, "The name of the branch must match"),
        (&rule.author_email_regex, "The author's email address must match"),
        (&rule.file_name_regex, "The names of files must not match"),
    ] {
        if let Some(pattern) = pattern.as_deref().filter(|pattern| !pattern.is_empty()) {
            all.push(format!("{before} `{pattern}`."));
        }
    }
    if let Some(most) = rule.max_file_size.filter(|most| *most > 0) {
        all.push(format!("Files can't be larger than {most} MB."));
    }
    for (is_on, words) in [
        (rule.member_check, "The author has to be a user of this server."),
        (rule.prevent_secrets, "Files that look like secrets are refused."),
        (rule.reject_non_dco_commits, "Commits need a `Signed-off-by` line."),
        (rule.commit_committer_check, "The committer's email address has to be a confirmed one of yours."),
        (rule.commit_committer_name_check, "The author's name has to be the one of your account."),
    ] {
        if is_on == Some(true) {
            all.push(words.to_owned());
        }
    }
    all
}
