//! Checks of a commit: Bitbucket's own pipelines with their steps, and what other programs told Bitbucket.

use asya_for_git_model::{Check, CheckState, CheckStep, Failure, FailureKind, ObjectId, RemoteRepository};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Bitbucket, Paged};
use crate::{
    Checks,
    api::{Ask, if_shown, if_told},
    links::safe,
    reading::{Each, unexpected},
    time::When,
};

/// The most pipelines of one commit whose steps are asked for. Further ones are told without them.
const PIPELINES: usize = 5;
/// How the key of a pipeline begins.
const PIPELINE: &str = "pipeline:";

#[derive(Deserialize)]
struct Pipeline {
    uuid: String,
    build_number: Option<u64>,
    target: Option<Target>,
    state: Option<State>,
    #[serde(default)]
    created_on: When,
    #[serde(default)]
    completed_on: When,
}

#[derive(Deserialize)]
struct Target {
    ref_name: Option<String>,
    selector: Option<Selector>,
}

#[derive(Deserialize)]
struct Selector {
    pattern: Option<String>,
}

#[derive(Deserialize)]
struct State {
    name: String,
    result: Option<Name>,
    stage: Option<Name>,
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

#[derive(Deserialize)]
struct Step {
    /// Every answer has it, but the description of the API doesn't.
    name: Option<String>,
    state: Option<State>,
    #[serde(default)]
    started_on: When,
    #[serde(default)]
    completed_on: When,
}

#[derive(Deserialize)]
struct Status {
    key: String,
    name: Option<String>,
    description: Option<String>,
    state: String,
    url: Option<String>,
}

/// The state of a check another program reported.
pub(super) fn status_state(state: &str) -> CheckState {
    match state {
        "SUCCESSFUL" => CheckState::Passed,
        "FAILED" => CheckState::Failed,
        "STOPPED" => CheckState::Cancelled,
        // `INPROGRESS`, and what comes one day.
        _ => CheckState::Running,
    }
}

/// The state of a pipeline or a step.
fn state_of(state: Option<&State>) -> CheckState {
    let Some(state) = state else { return CheckState::Running };
    if state.name != "COMPLETED" {
        // It waits for somebody to start the next step.
        let waits = state.stage.as_ref().is_some_and(|stage| matches!(stage.name.as_str(), "PAUSED" | "HALTED"));
        return if waits { CheckState::ActionNeeded } else { CheckState::Running };
    }
    match state.result.as_ref().map(|result| result.name.as_str()) {
        Some("SUCCESSFUL") => CheckState::Passed,
        Some("FAILED" | "ERROR" | "EXPIRED") => CheckState::Failed,
        Some("STOPPED") => CheckState::Cancelled,
        // `NOT_RUN`, and what comes one day.
        _ => CheckState::Skipped,
    }
}

impl Bitbucket {
    pub(super) async fn checks_of(&self, repository: &RemoteRepository, commit: &ObjectId) -> Result<Checks, Failure> {
        let mut checks = Checks::default();
        let mut numbers = Vec::new();
        let query = [("target.commit.hash", commit.as_str()), ("sort", "-created_on"), ("pagelen", "20")];
        let ask = Ask::polled(self.repo_url(&repository.key, &["pipelines"], &query)?);
        // 404 where pipelines are switched off.
        let list = if_shown(self.api.json::<Paged<Pipeline>>(ask).await, &mut checks.is_partial)?;
        let (Each(pipelines, lost), next, size) = list.map(|list| (list.values, list.next, list.size)).unwrap_or_default();
        // This list may have more without naming a next page.
        checks.is_partial |=
            lost > 0 || next.is_some() || size.is_some_and(|size| u64::try_from(pipelines.len()).is_ok_and(|len| size > len));
        let mut seen: Vec<(Option<String>, Option<String>)> = Vec::new();
        for pipeline in pipelines {
            // Its status is left out below, whether it is told here or was replaced.
            numbers.extend(pipeline.build_number);
            let (place, pattern) = pipeline.target.map(|it| (it.ref_name, it.selector.and_then(|it| it.pattern))).unwrap_or_default();
            // The newest first: an older one of the same kind was run again.
            if seen.contains(&(place.clone(), pattern.clone())) {
                continue;
            }
            seen.push((place, pattern.clone()));
            let steps = if seen.len() <= PIPELINES {
                let url = self.repo_url(&repository.key, &["pipelines", &pipeline.uuid, "steps"], &[("pagelen", "100")])?;
                if_told(self.paged::<Step>(Ask::polled(url)).await)?.map(|(steps, _)| steps.0).unwrap_or_default()
            } else {
                Vec::new()
            };
            let number = pipeline.build_number.map(|number| number.to_string());
            checks.all.push(Check {
                key: format!("{PIPELINE}{}", pipeline.uuid),
                name: pattern.filter(|pattern| !["", "**"].contains(&pattern.as_str())).unwrap_or_else(|| "Pipeline".to_owned()),
                group: Some("Pipelines".to_owned()),
                state: state_of(pipeline.state.as_ref()),
                summary: number.as_ref().map(|number| format!("#{number}")).unwrap_or_default(),
                seconds: pipeline.created_on.seconds_to(pipeline.completed_on),
                // Where the status of a pipeline leads.
                page: number.map(|number| self.page_of(&repository.key, &format!("/pipelines/results/{number}"))),
                steps: steps.into_iter().zip(1_usize..).map(read_step).collect(),
                // Where nobody told, it may be tried: the service refuses it if it has to.
                can_run_again: repository.can_push != Some(false) && pipeline.state.is_some_and(|state| state.name == "COMPLETED"),
            });
        }
        let url = self.repo_url(&repository.key, &["commit", commit.as_str(), "statuses"], &[("pagelen", "100")])?;
        // 404 for a commit that wasn't pushed yet.
        let statuses = if_shown(self.all::<Status>(url, 5).await, &mut checks.is_partial)?.unwrap_or_default();
        checks.is_partial |= statuses.is_partial;
        checks.all.extend(statuses.items.into_iter().filter(|status| !is_pipeline(status, &numbers)).map(read_status));
        Ok(checks)
    }

    /// Bitbucket has no call for this: the same is started once more, as its own page does it.
    pub(super) async fn start_again(&self, repository: &RemoteRepository, check: &Check) -> Result<(), Failure> {
        let Some(uuid) = check.key.strip_prefix(PIPELINE).filter(|uuid| !uuid.is_empty()) else {
            return Err(Failure::with_details(
                FailureKind::NoPermission,
                "Another program reported this check; it can't be run again from here.",
            ));
        };
        let pipeline: Value = self.api.json(Ask::get(self.repo_url(&repository.key, &["pipelines", uuid], &[])?)).await?;
        let target = pipeline.get("target").and_then(again).ok_or_else(|| unexpected("the pipeline doesn't say what it was run for"))?;
        self.api.ask(Ask::post(self.repo_url(&repository.key, &["pipelines"], &[])?, &json!({ "target": target }))).await?;
        Ok(())
    }
}

/// The target of a pipeline as it has to be written for a new one: only what the documentation of "Run a pipeline" has in its samples.
fn again(target: &Value) -> Option<Value> {
    let kind = target.get("type")?.as_str()?;
    let hash = |key: &str| Some(json!({ "type": "commit", "hash": target.get(key)?.get("hash")?.as_str()? }));
    let mut new = json!({ "type": kind, "commit": hash("commit")? });
    let texts: &[&str] = match kind {
        "pipeline_ref_target" => &["ref_type", "ref_name"],
        "pipeline_commit_target" => &[],
        "pipeline_pullrequest_target" => {
            new["destination_commit"] = hash("destination_commit")?;
            new["pullrequest"] = json!({ "id": target.get("pullrequest")?.get("id")? });
            &["source", "destination"]
        }
        _ => return None,
    };
    for key in texts {
        new[*key] = json!(target.get(*key)?.as_str()?);
    }
    // Only one that names a pipeline: that of a plain push has the type `default` or none.
    if let Some(selector) = target.get("selector")
        && let (Some(kind), Some(pattern)) = (selector.get("type").and_then(Value::as_str), selector.get("pattern").and_then(Value::as_str))
    {
        new["selector"] = json!({ "type": kind, "pattern": pattern });
    }
    Some(new)
}

fn read_step((step, number): (Step, usize)) -> CheckStep {
    CheckStep {
        name: step.name.filter(|name| !name.is_empty()).unwrap_or_else(|| format!("Step {number}")),
        state: state_of(step.state.as_ref()),
        seconds: step.started_on.seconds_to(step.completed_on),
    }
}

/// Whether a status is that of a pipeline which is told already. Only its address says so (seen at public repositories on 2026-12-31).
fn is_pipeline(status: &Status, numbers: &[u64]) -> bool {
    let number = status.url.as_deref().and_then(|url| url.rsplit_once("/pipelines/results/").or_else(|| url.rsplit_once("#!/results/")));
    number.and_then(|(_, number)| number.trim_end_matches('/').parse::<u64>().ok()).is_some_and(|number| numbers.contains(&number))
}

fn read_status(status: Status) -> Check {
    Check {
        name: status.name.filter(|name| !name.is_empty()).unwrap_or_else(|| status.key.clone()),
        key: format!("status:{}", status.key),
        group: None,
        state: status_state(&status.state),
        summary: status.description.unwrap_or_default(),
        seconds: None,
        page: safe(status.url.as_deref()),
        steps: Vec::new(),
        can_run_again: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(value: Value) -> CheckState {
        state_of(Some(&serde_json::from_value(value).unwrap()))
    }

    #[test]
    fn every_state_is_known() {
        for (result, wanted) in [
            ("SUCCESSFUL", CheckState::Passed),
            ("FAILED", CheckState::Failed),
            ("ERROR", CheckState::Failed),
            ("EXPIRED", CheckState::Failed),
            ("STOPPED", CheckState::Cancelled),
            ("NOT_RUN", CheckState::Skipped),
            ("SOMETHING_NEW", CheckState::Skipped),
        ] {
            assert_eq!(state(json!({ "name": "COMPLETED", "result": { "name": result } })), wanted, "{result}");
        }
        assert_eq!(state(json!({ "name": "PENDING" })), CheckState::Running);
        assert_eq!(state(json!({ "name": "IN_PROGRESS", "stage": { "name": "RUNNING" } })), CheckState::Running);
        assert_eq!(state(json!({ "name": "IN_PROGRESS", "stage": { "name": "PAUSED" } })), CheckState::ActionNeeded);
        assert_eq!(state_of(None), CheckState::Running);
    }

    #[test]
    fn a_pipeline_is_started_for_the_same() {
        // developer.atlassian.com/cloud/bitbucket/rest/api-group-pipelines, "Run a pipeline"; what an answer has more is left out.
        let wanted = json!({
            "commit": { "hash": "a3c4e02c9a3755eccdc3764e6ea13facdf30f923", "type": "commit" },
            "selector": { "type": "custom", "pattern": "Deploy to production" },
            "type": "pipeline_ref_target", "ref_name": "master", "ref_type": "branch"
        });
        let mut told = wanted.clone();
        told["commit"]["links"] = json!({});
        told["more"] = json!(1);
        assert_eq!(again(&told), Some(wanted));
        let wanted = json!({
            "type": "pipeline_pullrequest_target", "source": "pull-request-branch", "destination": "master",
            "destination_commit": { "type": "commit", "hash": "9f848b7" }, "commit": { "type": "commit", "hash": "1a372fc" },
            "pullrequest": { "id": 3 }, "selector": { "type": "pull-requests", "pattern": "**" }
        });
        assert_eq!(again(&wanted), Some(wanted.clone()));
        assert_eq!(again(&json!({ "type": "something_new", "commit": { "hash": "1a372fc" } })), None);
        assert_eq!(again(&json!({ "type": "pipeline_ref_target" })), None);
    }

    #[test]
    fn a_pipeline_is_not_told_twice() {
        let is = |url: &str| {
            let status = json!({ "key": "k", "state": "FAILED", "url": url });
            is_pipeline(&serde_json::from_value(status).unwrap(), &[12])
        };
        assert!(is("https://bitbucket.org/a/b/pipelines/results/12"));
        assert!(is("https://bitbucket.org/a/b/addon/pipelines/home#!/results/12"));
        assert!(!is("https://bitbucket.org/a/b/pipelines/results/13"));
        assert!(!is("https://ci.example/results/12"));
    }
}
