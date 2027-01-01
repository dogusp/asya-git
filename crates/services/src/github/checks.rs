//! Checks of a commit: jobs of Actions, runs of other apps, and the older statuses, all in one question.

use asya_for_git_model::{Check, CheckState, CheckStep, Failure, FailureKind, ObjectId, RemoteRepository};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{GitHub, Object, PageInfo};
use crate::{
    Checks,
    api::Ask,
    links::safe,
    reading::{Each, unread},
    time::When,
};

const CHECKS: &str = "query($owner: String!, $name: String!, $commit: GitObjectID!, $after: String) {
    repository(owner: $owner, name: $name) { object(oid: $commit) { ... on Commit { statusCheckRollup {
    contexts(first: 100, after: $after) { pageInfo { hasNextPage endCursor } nodes { __typename
        ... on CheckRun { databaseId name status conclusion title startedAt completedAt detailsUrl url
            steps(first: 50) { nodes { name status conclusion secondsToCompletion } }
            checkSuite { app { slug name } workflowRun { workflow { name } } } }
        ... on StatusContext { id context state description targetUrl } } } } } } } }";

/// The app behind GitHub Actions, the only one whose runs can be started again from outside: `check-runs/…/rerequest` is for the app that made
/// the run (docs.github.com/en/rest/checks/runs).
const ACTIONS: &str = "github-actions";
/// How the key of such a run begins. The number after it is that of the job: the documentation of both shows the same one.
const JOB: &str = "job:";

/// `StatusState`: what all checks are together, and what an older status says.
pub(super) fn status_state(state: &str) -> CheckState {
    match state {
        "SUCCESS" => CheckState::Passed,
        "FAILURE" | "ERROR" => CheckState::Failed,
        // `PENDING`, `EXPECTED`, and what comes one day.
        _ => CheckState::Running,
    }
}

/// `CheckStatusState` and `CheckConclusionState`.
fn run_state(status: &str, conclusion: Option<&str>) -> CheckState {
    if status != "COMPLETED" {
        return CheckState::Running;
    }
    match conclusion {
        Some("SUCCESS") => CheckState::Passed,
        Some("FAILURE" | "TIMED_OUT" | "STARTUP_FAILURE") => CheckState::Failed,
        Some("ACTION_REQUIRED") => CheckState::ActionNeeded,
        Some("CANCELLED") => CheckState::Cancelled,
        // `NEUTRAL`, `SKIPPED`, `STALE`: without a result that counts. So is one that is not known.
        _ => CheckState::Skipped,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    database_id: Option<u64>,
    name: String,
    status: String,
    conclusion: Option<String>,
    title: Option<String>,
    #[serde(default)]
    started_at: When,
    #[serde(default)]
    completed_at: When,
    details_url: Option<String>,
    url: Option<String>,
    steps: Option<Steps>,
    check_suite: Option<Suite>,
}

#[derive(Deserialize)]
struct Steps {
    #[serde(default)]
    nodes: Each<Step>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    name: String,
    status: String,
    conclusion: Option<String>,
    seconds_to_completion: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Suite {
    app: Option<App>,
    workflow_run: Option<WorkflowRun>,
}

#[derive(Deserialize)]
struct App {
    slug: String,
    name: String,
}

#[derive(Deserialize)]
struct WorkflowRun {
    workflow: Option<super::Named>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    id: String,
    context: String,
    state: String,
    description: Option<String>,
    target_url: Option<String>,
}

impl GitHub {
    pub(super) async fn checks_of(&self, repository: &RemoteRepository, commit: &ObjectId) -> Result<Checks, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Commit {
            status_check_rollup: Option<Rollup>,
        }
        #[derive(Deserialize)]
        struct Rollup {
            contexts: Contexts,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Contexts {
            #[serde(default)]
            page_info: PageInfo,
            #[serde(default)]
            nodes: Each<Value>,
        }
        let mut checks = Checks::default();
        let mut after = None::<String>;
        for _ in 0..10 {
            let answer = self.about::<Object<Commit>>(repository, CHECKS, json!({ "commit": commit.as_str(), "after": after })).await?;
            let Some(rollup) = answer.data.object.and_then(|commit| commit.status_check_rollup) else {
                // Nothing there and an error is not the same as no checks.
                return answer.failure.map_or(Ok(checks), Err);
            };
            // An error beside them means that something in them is kept back.
            checks.is_partial |= answer.failure.is_some() || rollup.contexts.nodes.1 > 0;
            for context in rollup.contexts.nodes.0 {
                let check = read_context(context, repository.can_push != Some(false));
                checks.is_partial |= check.is_none();
                checks.all.extend(check);
            }
            after = rollup.contexts.page_info.next();
            if after.is_none() {
                return Ok(checks);
            }
        }
        checks.is_partial = true;
        Ok(checks)
    }

    pub(super) async fn rerun(&self, repository: &RemoteRepository, check: &Check) -> Result<(), Failure> {
        let job = check.key.strip_prefix(JOB).filter(|job| !job.is_empty() && job.bytes().all(|byte| byte.is_ascii_digit()));
        let Some(job) = job else {
            return Err(Failure::with_details(FailureKind::NoPermission, "Only jobs of GitHub Actions can be run again from outside."));
        };
        let (owner, name) = Self::names(repository)?;
        let url = self.api.url(&["repos", owner, name, "actions", "jobs", job, "rerun"], &[]);
        self.api.ask(Ask::post(url, &json!({}))).await?;
        Ok(())
    }
}

/// None for one that can't be read, or of a kind that comes one day.
fn read_context(value: Value, may_try: bool) -> Option<Check> {
    let read = match value.get("__typename").and_then(Value::as_str) {
        Some("CheckRun") => serde_json::from_value(value).map(|run| read_run(run, may_try)),
        Some("StatusContext") => serde_json::from_value(value).map(read_status),
        _ => return None,
    };
    read.inspect_err(unread).ok()
}

/// `may_try`: nobody told that this account may not push.
fn read_run(run: Run, may_try: bool) -> Check {
    let (app, workflow) = run.check_suite.map(|suite| (suite.app, suite.workflow_run)).unwrap_or_default();
    let is_action = app.as_ref().is_some_and(|app| app.slug == ACTIONS);
    let workflow = workflow.and_then(|run| run.workflow).map(|workflow| workflow.name);
    let step = |step: Step| CheckStep {
        state: run_state(&step.status, step.conclusion.as_deref()),
        name: step.name,
        seconds: step.seconds_to_completion,
    };
    Check {
        key: match run.database_id {
            Some(id) if is_action => format!("{JOB}{id}"),
            Some(id) => format!("run:{id}"),
            None => format!("run:{}", run.name),
        },
        state: run_state(&run.status, run.conclusion.as_deref()),
        name: run.name,
        group: workflow.or_else(|| app.map(|app| app.name)),
        summary: run.title.unwrap_or_default(),
        seconds: run.started_at.seconds_to(run.completed_at),
        // The first one is the app's own page, wherever that is.
        page: safe(run.details_url.as_deref()).or_else(|| safe(run.url.as_deref())),
        steps: run.steps.map(|steps| steps.nodes.0.into_iter().map(step).collect()).unwrap_or_default(),
        // docs.github.com/en/actions, "Re-running workflows and jobs": "People with write permissions".
        can_run_again: may_try && is_action && run.database_id.is_some() && run.status == "COMPLETED",
    }
}

fn read_status(status: Status) -> Check {
    Check {
        key: format!("status:{}", status.id),
        name: status.context,
        group: None,
        state: status_state(&status.state),
        summary: status.description.unwrap_or_default(),
        seconds: None,
        page: safe(status.target_url.as_deref()),
        steps: Vec::new(),
        can_run_again: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_conclusion_has_a_state() {
        for (conclusion, wanted) in [
            ("ACTION_REQUIRED", CheckState::ActionNeeded),
            ("CANCELLED", CheckState::Cancelled),
            ("FAILURE", CheckState::Failed),
            ("NEUTRAL", CheckState::Skipped),
            ("SKIPPED", CheckState::Skipped),
            ("STALE", CheckState::Skipped),
            ("STARTUP_FAILURE", CheckState::Failed),
            ("SUCCESS", CheckState::Passed),
            ("TIMED_OUT", CheckState::Failed),
            ("SOMETHING_NEW", CheckState::Skipped),
        ] {
            assert_eq!(run_state("COMPLETED", Some(conclusion)), wanted, "{conclusion}");
        }
        assert_eq!(run_state("COMPLETED", None), CheckState::Skipped);
        for status in ["IN_PROGRESS", "PENDING", "QUEUED", "REQUESTED", "WAITING", "SOMETHING_NEW"] {
            assert_eq!(run_state(status, None), CheckState::Running, "{status}");
        }
        assert_eq!(status_state("EXPECTED"), CheckState::Running);
        assert_eq!(status_state("ERROR"), CheckState::Failed);
    }
}
