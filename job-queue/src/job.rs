use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    InProgress,
    Completed,
    Failed
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: u64,
    pub payload: String,
    pub status: JobStatus,
    pub attempts: u8,
    pub taken_at: Option<SystemTime>
}

impl Job {
    pub fn new(id: u64, payload: String) -> Self {
        Self {
            id: id,
            payload: payload,
            status: JobStatus::Pending,
            attempts: 3,
            taken_at: None
        }
    }
}


use std::{collections::{HashMap, VecDeque}};


#[derive(Debug, Default)]
pub struct JobStore {
    pub pending: VecDeque<Job>,
    pub in_progress: HashMap<u64, Job>,
    pub completed: Vec<Job>,
    pub failed: Vec<Job>
}


impl JobStore {
    
    pub fn new() -> Self {
            Self::default()
    }

    pub fn insert(&mut self, job: Job){
        self.pending.push_back(job);
    }
    pub fn take(&mut self) -> Option<Job> {
        /*
        let result: Option<Job> = match self.pending.front() {
            Some(self.pending.front()) => Some(self.pending.front()),
            None => None,
        };
        result
        */
        let mut job = self.pending.pop_front()?;
        job.status = JobStatus::InProgress;
        job.taken_at = Some(SystemTime::now());
        job.attempts -= 1;
        self.in_progress.insert(job.id, job.clone());
        Some(job)
    }

    pub fn complete(&mut self, job_id: u64) -> bool {
        if let Some(mut job) = self.in_progress.remove(&job_id) {
            job.status = JobStatus::Completed;
            self.completed.push(job);
            true
        } else  {
            false
        }
    }
    pub fn requeue(&mut self, job_id: u64) -> bool {
        if let Some(mut job) = self.in_progress.remove(&job_id) {
            job.status = crate::job::JobStatus::Pending;
            job.taken_at = None;
            self.pending.push_back(job);
            true
        } else {
            false
        }
    }
    pub fn mark_failed(&mut self, job_id: u64) -> bool {
        if let Some(mut job) = self.in_progress.remove(&job_id) {
            job.status = JobStatus::Failed;
            self.failed.push(job);
            true
        } else  {
            false
        }
    }
}