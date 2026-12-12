use job_queue::{
    job::{Job, JobStatus, JobStore},
    retry::RetryManager,
};
use std::time::{Duration, Instant, UNIX_EPOCH};

const TIMEOUT: Duration = Duration::from_secs(60);

fn claimed_job(id: u64, attempts: u8, start: Instant) -> Job {
    let mut job = Job::new(id, "work".into());
    job.status = JobStatus::InProgress;
    job.attempts = attempts;
    job.taken_at = Some(start);
    job
}

#[test]
fn a_job_that_has_never_been_taken_does_not_expire() {
    let retry = RetryManager::new(3, TIMEOUT);
    let pending = Job::new(100, "waiting".into());
    assert!(!retry.is_expired(&pending));
}

#[test]
fn expiration_uses_elapsed_time_from_the_current_claim() {
    let retry = RetryManager::new(3, TIMEOUT);
    let now = Instant::now();
    let mut job = claimed_job(100, 1, now);
    // Even an old wall-clock timestamp must not expire a fresh live claim.
    job.taken_at_system = Some(UNIX_EPOCH);
    assert!(!retry.is_expired(&job));

    job.taken_at = Some(now - TIMEOUT);
    assert!(retry.is_expired(&job));
}

#[test]
fn retry_limit_counts_retries_after_the_first_take() {
    let retry = RetryManager::new(3, TIMEOUT);
    let mut job = claimed_job(100, 3, Instant::now());
    assert!(retry.can_retry(&job));
    job.attempts = 4;
    assert!(!retry.can_retry(&job));
}

#[test]
fn timeout_scan_reports_requeue_and_failure_and_skips_live_jobs() {
    let retry = RetryManager::new(1, TIMEOUT);
    let now = Instant::now();
    let expired = now - TIMEOUT;
    let mut store = JobStore::new();
    store.in_progress.insert(100, claimed_job(100, 1, expired));
    store.in_progress.insert(101, claimed_job(101, 2, expired));
    store.in_progress.insert(102, claimed_job(102, 1, now));

    // The store is a HashMap; the retry decisions matter, their iteration order doesn't.
    let mut decisions = retry.check_timeouts(&store);
    decisions.sort_unstable();
    assert_eq!(decisions, vec![(100, true), (101, false)]);
    assert_eq!(store.in_progress.len(), 3);
}
