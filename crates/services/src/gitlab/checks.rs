//! Checks of a commit: the jobs of its pipelines, and what other programs told GitLab.

use std::{cmp::Reverse, collections::HashSet, time::Duration};

use asya_for_git_model::{Check, CheckState, Failure, FailureKind, ObjectId, RemoteRepository};
use serde::Deserialize;
use serde_json::json;

use super::GitLab;
use crate::{
    Checks,
    api::{Ask, if_shown, if_told},
    links::safe,
    reading::Each,
    time::When,
};

/// The most pipelines of one commit whose jobs are asked for: one for the branch, one for the merge request, some for tags and schedules. The
/// jobs of further ones are told as statuses, which can't be run again from here.
const PIPELINES: usize = 5;
/// How the key of a job begins.
const JOB: &str = "job:";

/// `PipelineStatusEnum` and the states of jobs, in small or large letters.
pub(super) fn pipeline_state(status: &str) -> CheckState {
    match status.to_ascii_lowercase().as_str() {
        "success" => CheckState::Passed,
        "failed" => CheckState::Failed,
        "canceled" | "canceling" => CheckState::Cancelled,
        "skipped" => CheckState::Skipped,
        "manual" => CheckState::ActionNeeded,
        // created, pending, preparing, running, scheduled, waiting_for_callback, waiting_for_resource, and what comes one day.
        _ => CheckState::Running,
    }
}

/// The state of a job that may fail, or that nobody has to start, doesn't count.
fn job_state(status: &str, may_fail: bool) -> CheckState {
    match pipeline_state(status) {
        CheckState::Failed | CheckState::ActionNeeded if may_fail => CheckState::Skipped,
        state => state,
    }
}

#[derive(Deserialize)]
struct Pipeline {
    id: u64,
    source: Option<String>,
    #[serde(rename = "ref")]
    at: Option<String>,
}

#[derive(Deserialize)]
struct Job {
    id: u64,
    name: String,
    stage: Option<String>,
    status: String,
    duration: Option<f64>,
    web_url: Option<String>,
    #[serde(default)]
    allow_failure: bool,
    failure_reason: Option<String>,
}

#[derive(Deserialize)]
struct Status {
    id: u64,
    /// The documentation leaves it out; the source of 18.0 has it (`lib/api/entities/commit_status.rb`).
    pipeline_id: Option<u64>,
    #[serde(rename = "ref")]
    at: Option<String>,
    name: Option<String>,
    #[allow(clippy::struct_field_names, reason = "it is the name at the service")]
    status: String,
    description: Option<String>,
    target_url: Option<String>,
    #[serde(default)]
    allow_failure: bool,
    #[serde(default)]
    started_at: When,
    #[serde(default)]
    finished_at: When,
}

impl GitLab {
    pub(super) async fn checks_of(&self, repository: &RemoteRepository, commit: &ObjectId) -> Result<Checks, Failure> {
        let url = |rest: &[&str], query: &[(&str, &str)]| self.project_url(&repository.key, rest, query);
        let mut checks = Checks::default();
        let query = [("sha", commit.as_str()), ("per_page", "100")];
        // Pipelines can be for members only, while the statuses are not.
        let pipelines = if_told(self.api.list::<Pipeline>(Ask::polled(url(&["pipelines"], &query))).await)?;
        let are_told = pipelines.is_some();
        let (Each(pipelines, lost), next) = pipelines.unwrap_or_default();
        checks.is_partial = lost > 0 || next.is_some();
        // The newest first; an older one for the same place was replaced by it.
        let mut seen = HashSet::new();
        let (current, replaced): (Vec<Pipeline>, Vec<Pipeline>) =
            pipelines.into_iter().partition(|pipeline| seen.insert((pipeline.source.clone(), pipeline.at.clone())));
        let replaced: HashSet<u64> = replaced.into_iter().map(|pipeline| pipeline.id).collect();
        let mut jobs = HashSet::new();
        for pipeline in current.iter().take(PIPELINES) {
            let address = url(&["pipelines", &pipeline.id.to_string(), "jobs"], &[("per_page", "100")]);
            // Every job is among the statuses as well, so one that isn't told here is told there.
            let list = if_told(self.api.whole_list::<Job>(address, 5).await)?.unwrap_or_default();
            for job in list.items {
                jobs.insert(job.id);
                checks.all.push(read_job(job, repository.can_push != Some(false)));
            }
        }
        // The newest first, so that what is cut off is the oldest.
        let query = [("order_by", "id"), ("sort", "desc"), ("per_page", "100")];
        let address = url(&["repository", "commits", commit.as_str(), "statuses"], &query);
        // 404 for a commit that wasn't pushed yet.
        let statuses = if_shown(self.api.whole_list::<Status>(address, 5).await, &mut checks.is_partial)?.unwrap_or_default();
        checks.is_partial |= statuses.is_partial;
        // They are those of all pipelines. Where the pipelines aren't told, the newest of a name at a place replaced the others.
        let mut names = HashSet::new();
        let mut statuses = statuses.items;
        statuses.sort_by_key(|status| Reverse(status.id));
        statuses.retain(|status| {
            !jobs.contains(&status.id)
                && !status.pipeline_id.is_some_and(|id| replaced.contains(&id))
                && (are_told || names.insert((status.name.clone(), status.at.clone())))
        });
        checks.all.extend(statuses.into_iter().rev().map(read_status));
        Ok(checks)
    }

    pub(super) async fn retry(&self, repository: &RemoteRepository, check: &Check) -> Result<(), Failure> {
        let job = check.key.strip_prefix(JOB).filter(|job| !job.is_empty() && job.bytes().all(|byte| byte.is_ascii_digit()));
        let Some(job) = job else {
            return Err(Failure::with_details(
                FailureKind::NoPermission,
                "Another program reported this check; it can't be run again from here.",
            ));
        };
        self.api.ask(Ask::post(self.project_url(&repository.key, &["jobs", job, "retry"], &[]), &json!({}))).await?;
        Ok(())
    }
}

/// `may_try`: nobody told that this account may not push.
fn read_job(job: Job, may_try: bool) -> Check {
    let seconds = job.duration.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()).map(|time| time.as_secs());
    Check {
        key: format!("{JOB}{}", job.id),
        name: job.name,
        group: job.stage,
        state: job_state(&job.status, job.allow_failure),
        // A word such as `script_failure`.
        summary: job.failure_reason.map(|reason| reason.replace('_', " ")).unwrap_or_default(),
        seconds,
        page: safe(job.web_url.as_deref()),
        steps: Vec::new(),
        // docs.gitlab.com/ci/jobs, "Retry jobs": those that passed, failed or were cancelled, by those who may push.
        can_run_again: may_try && matches!(job.status.as_str(), "success" | "failed" | "canceled"),
    }
}

fn read_status(status: Status) -> Check {
    Check {
        key: format!("status:{}", status.id),
        name: status.name.filter(|name| !name.is_empty()).unwrap_or_else(|| "default".to_owned()),
        group: None,
        state: job_state(&status.status, status.allow_failure),
        summary: status.description.unwrap_or_default(),
        seconds: status.started_at.seconds_to(status.finished_at),
        page: safe(status.target_url.as_deref()),
        steps: Vec::new(),
        can_run_again: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_is_known() {
        for (status, wanted) in [
            ("CANCELED", CheckState::Cancelled),
            ("CANCELING", CheckState::Cancelled),
            ("CREATED", CheckState::Running),
            ("FAILED", CheckState::Failed),
            ("MANUAL", CheckState::ActionNeeded),
            ("PENDING", CheckState::Running),
            ("PREPARING", CheckState::Running),
            ("RUNNING", CheckState::Running),
            ("SCHEDULED", CheckState::Running),
            ("SKIPPED", CheckState::Skipped),
            ("SUCCESS", CheckState::Passed),
            ("WAITING_FOR_CALLBACK", CheckState::Running),
            ("WAITING_FOR_RESOURCE", CheckState::Running),
            ("SOMETHING_NEW", CheckState::Running),
        ] {
            assert_eq!(pipeline_state(status), wanted, "{status}");
        }
        assert_eq!(job_state("failed", true), CheckState::Skipped);
        assert_eq!(job_state("manual", true), CheckState::Skipped);
        assert_eq!(job_state("running", true), CheckState::Running);
        assert_eq!(job_state("failed", false), CheckState::Failed);
    }
}
