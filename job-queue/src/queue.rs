use crate::job::{Job, JobStore};

pub struct QueueManager {
    job_store: JobStore,
    next_id: u64
}

impl QueueManager {
    pub fn new() -> Self {
        Self {
            job_store: JobStore::default(),
            next_id: 100
        }
    }

    pub fn add(&mut self, payload: String,) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let current_job: Job = Job::new(id, payload);
        self.job_store.insert(current_job);
        id
    }

    pub fn take(&mut self) -> Option<Job> {
        self.job_store.take()
    }
    pub fn confirm(&mut self, job_id: u64) -> bool {
        self.job_store.complete(job_id)
    }
}