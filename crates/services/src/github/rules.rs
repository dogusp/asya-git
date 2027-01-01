//! What a branch asks for: rulesets, and the older protection of branches.

use asya_for_git_model::{BranchName, Failure, FailureKind, RemoteRepository, Rules};
use serde::Deserialize;
use serde_json::{Value, json};

use super::GitHub;
use crate::{api::Partly, reading::branch_text};

const PROTECTION: &str = "query($owner: String!, $name: String!, $ref: String!) { repository(owner: $owner, name: $name) {
    ref(qualifiedName: $ref) { refUpdateRule { requiredApprovingReviewCount requiresSignatures allowsForcePushes requiresLinearHistory
        viewerCanPush } } } }";

/// A rule of a ruleset.
#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: Value,
}

/// The older protection, as it holds for this account.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools, reason = "it is what GitHub answers")]
struct Protection {
    required_approving_review_count: Option<u64>,
    #[serde(default)]
    requires_signatures: bool,
    #[serde(default = "super::yes")]
    allows_force_pushes: bool,
    #[serde(default)]
    requires_linear_history: bool,
    #[serde(default = "super::yes")]
    viewer_can_push: bool,
}

impl GitHub {
    pub(super) async fn rules_of(&self, repository: &RemoteRepository, branch: &BranchName) -> Result<Rules, Failure> {
        #[derive(Deserialize)]
        struct Data {
            #[serde(rename = "ref")]
            at: Option<Ref>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Ref {
            ref_update_rule: Option<Protection>,
        }
        let (owner, name) = Self::names(repository)?;
        let branch = branch_text(branch)?;
        // The rules hold for a branch that isn't there yet too. The slash of a name is part of it.
        let url = self.api.url(&["repos", owner, name, "rules", "branches", branch], &[("per_page", "100")]);
        let mut all = Rules::default();
        match self.api.whole_list::<Rule>(url, 5).await {
            Ok(rules) => {
                all.is_partial = rules.is_partial;
                for rule in &rules.items {
                    add(&mut all, rule);
                }
            }
            // Plans without rulesets answer 403 for a private repository: "Upgrade to GitHub Pro or make this repository public to enable this
            // feature." Then there are none. Any other refusal keeps some back.
            Err(refusal) if matches!(refusal.failure.kind, FailureKind::NoPermission | FailureKind::NotFound) => {
                all.is_partial = !refusal.failure.details.starts_with("Upgrade to ");
            }
            Err(refusal) => return Err(refusal.into()),
        }
        let variables = json!({ "ref": format!("refs/heads/{branch}") });
        let Partly { data, failure } = self.about::<Data>(repository, PROTECTION, variables).await?;
        all.is_partial |= failure.is_some();
        if let Some(rule) = data.at.and_then(|at| at.ref_update_rule) {
            all.needs_pull_request |= rule.required_approving_review_count.is_some();
            all.protected |= !rule.viewer_can_push || all.needs_pull_request;
            all.needs_signature |= rule.requires_signatures;
            all.no_force_push |= !rule.allows_force_pushes;
            if rule.requires_linear_history {
                all.others.push(LINEAR.to_owned());
            }
        }
        all.others.sort();
        all.others.dedup();
        Ok(all)
    }
}

const LINEAR: &str = "Merge commits are not allowed.";

/// Adds a rule: docs.github.com/en/rest/repos/rules, "Get rules for a branch".
fn add(all: &mut Rules, rule: &Rule) {
    let text = |key: &str| rule.parameters.get(key).and_then(Value::as_str);
    let list = |key: &str| {
        let list = rule.parameters.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
        list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
    };
    let number = |key: &str| rule.parameters.get(key).and_then(Value::as_u64);
    let pattern = |what: &str| {
        let is_not = rule.parameters.get("negate").and_then(Value::as_bool).unwrap_or(false);
        let how = match (text("operator")?, is_not) {
            ("starts_with", false) => "must start with",
            ("starts_with", true) => "must not start with",
            ("ends_with", false) => "must end with",
            ("ends_with", true) => "must not end with",
            ("contains", false) => "must contain",
            ("contains", true) => "must not contain",
            (_, false) => "must match",
            (_, true) => "must not match",
        };
        Some(format!("{what} {how} `{}`.", text("pattern")?))
    };
    let words = match rule.kind.as_str() {
        "pull_request" => {
            all.needs_pull_request = true;
            all.protected = true;
            None
        }
        // "Only allow users with bypass permission to update matching refs."
        "update" => {
            all.protected = true;
            None
        }
        "required_signatures" => {
            all.needs_signature = true;
            None
        }
        "non_fast_forward" => {
            all.no_force_push = true;
            None
        }
        "required_linear_history" => Some(LINEAR.to_owned()),
        "required_status_checks" => Some("Required checks have to pass first.".to_owned()),
        "required_deployments" => Some("Required deployments have to succeed first.".to_owned()),
        "commit_message_pattern" => pattern("The commit message"),
        "commit_author_email_pattern" => pattern("The author's email address"),
        "committer_email_pattern" => pattern("The committer's email address"),
        "branch_name_pattern" => pattern("The name of the branch"),
        "file_path_restriction" => Some(format!("These files can't be changed: {}.", list("restricted_file_paths"))),
        "file_extension_restriction" => Some(format!("Files with these endings can't be added: {}.", list("restricted_file_extensions"))),
        "max_file_path_length" => number("max_file_path_length").map(|most| format!("Paths can't be longer than {most} characters.")),
        "max_file_size" => number("max_file_size").map(|most| format!("Files can't be larger than {most} MB.")),
        // They don't concern a push to a branch that is there, or only the merge at GitHub.
        "creation"
        | "deletion"
        | "tag_name_pattern"
        | "merge_queue"
        | "workflows"
        | "code_scanning"
        | "code_quality"
        | "code_coverage"
        | "copilot_code_review"
        | "license_compliance_scanning" => None,
        // What comes one day.
        _ => {
            all.is_partial = true;
            None
        }
    };
    all.others.extend(words);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_become_words() {
        let mut all = Rules::default();
        let rules = json!([
            { "type": "commit_message_pattern", "parameters": { "operator": "starts_with", "pattern": "LH-", "negate": false } },
            { "type": "commit_author_email_pattern", "parameters": { "operator": "contains", "pattern": "@evil", "negate": true } },
            { "type": "branch_name_pattern", "parameters": { "operator": "something_new", "pattern": "^a" } },
            { "type": "committer_email_pattern" },
            { "type": "max_file_size", "parameters": { "max_file_size": 100 } },
            { "type": "file_path_restriction", "parameters": { "restricted_file_paths": ["a/**", "b"] } },
            { "type": "something_new", "parameters": 7 },
        ]);
        for rule in serde_json::from_value::<Vec<Rule>>(rules).unwrap() {
            add(&mut all, &rule);
        }
        assert_eq!(
            all.others,
            [
                "The commit message must start with `LH-`.",
                "The author's email address must not contain `@evil`.",
                "The name of the branch must match `^a`.",
                "Files can't be larger than 100 MB.",
                "These files can't be changed: a/**, b.",
            ]
        );
        assert!(!all.protected && !all.needs_pull_request);
        // One that isn't known may ask for anything.
        assert!(all.is_partial);
        let mut known = Rules::default();
        for kind in ["deletion", "merge_queue"] {
            add(&mut known, &Rule { kind: kind.to_owned(), parameters: Value::Null });
        }
        assert_eq!(known, Rules::default());
    }
}
