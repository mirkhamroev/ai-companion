use std::time::{Duration, Instant};

use crate::job::{Job, JobStore, JobStatus};

pub struct RetryManager {
    timeout: Duration,
    max_retries: u8
}

impl RetryManager {
    pub fn new(max_retries: u8, timeout: Duration) -> Self {
        Self {
            timeout,
            max_retries
        }
    }
    pub fn is_expired(&self, job: &Job) -> bool {
            if let Some(taken_time) = job.taken_at {
                let delta = Instant::now() - taken_time;
                if delta >= self.timeout {
                    true
                } else {
                    false
                }
            } else {
                eprintln!("Taken Time instance equals to None!");
                false
            }
    }
    pub fn can_retry(&self, job: &Job) -> bool {
        if job.attempts <= self.max_retries {
            true
        } else {
            false
        }
    }
    pub fn check_timeouts(&self, job_store: &JobStore) -> Vec<(u64, bool)> {
        //let mut result: Vec<(u64, bool)> = Vec::new();
        // for (id, job) in job_store.in_progress.iter_mut() {
        //     if job.status == JobStatus::InProgress {
        //         if self.is_expired(job) {
        //             if self.can_retry(job) {
        //                 job_store.requeue(*id);
        //             } else {
        //                 job_store.mark_failed(*id);
        //             }
        //         }
        //     }
        // }
        

        // &id will be copied by & reference, keeps the reference to the jobs
        // .then() only executed if the statement is true. 
        // .collects every tuple into one Vec<(u64, bool)>
        job_store.in_progress.iter().filter_map(|(&id, job)| {
            (job.status == JobStatus::InProgress && self.is_expired(job)).then(|| (id, self.can_retry(job)))
        }).collect()

        // for (job_id, can_retry) in expired {
        //     if can_retry {
        //         job_store.requeue(job_id);
        //         eprintln!("Job with {}: EXPIRED", job_id);
        //     } else {
        //         job_store.mark_failed(job_id);
        //         eprintln!("Job with {}: FAILED: ", job_id);
        //     }
        // }

    }
}