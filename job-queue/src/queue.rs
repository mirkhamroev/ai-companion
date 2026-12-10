use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::file_handling::PersistenceManager;
use crate::job::{Job, JobStore};
use crate::command::{Command, Response};
use crate::retry::RetryManager;

pub struct QueueManager {
    job_store: JobStore,
    retry_manager: RetryManager,
    file_manager: PersistenceManager,
    next_id: u64
}

impl QueueManager {
    pub fn new() -> Self {
        Self {
            job_store: JobStore::default(),
            retry_manager: RetryManager::new(3, Duration::from_secs(5)),
            file_manager: PersistenceManager::new("data/"),
            next_id: 100
        }
    }

    // This function returns the response for our every request
    pub fn accept_command(&mut self, log_num:u64, command: Command) -> Response {
        // handle command using self.add(), self.take(), etc.
        match command {
            Command::ADD { payload } => {
                let id = self.add(payload.clone());
                self.file_manager.append_event(format!("{log_num}|ADD|{id}|{}", &payload)).unwrap();
                eprintln!("Job with ID : {id} has been added");
                Response::Add { id }
            },
            Command::CONFIRM { job_id } => {
                let is_confirmed = self.confirm(job_id);
                if is_confirmed {
                    self.file_manager.append_event(format!("{log_num}|CONFIRM|{job_id}")).unwrap();
                }
                eprintln!("Job with ID:{job_id}, confirmed : {is_confirmed}");
                Response::Confirmed { job_id, success: is_confirmed }
            },
            Command::TAKE => {
                if let Some(job) = self.take() {
                    let timestamp = job.taken_at_system.expect("take() sets taken_at_system")
                                        .duration_since(UNIX_EPOCH)
                                        .unwrap()
                                        .as_secs();
                    self.file_manager.append_event(format!("{log_num}|TAKE|{}|{}|{}",job.id,job.attempts, timestamp)).unwrap();
                    eprintln!("Job with ID : {} has been taken into InProgress", job.id);
                    Response::Taken(Some(job))
                } else {
                    Response::Taken(None)
                }
                
            },
            // _ => {
            //     eprintln!("When accepting command error has been occured!");
            //     Response::Error("Error: Command Not Found!".to_string())
            // }
            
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

    pub fn check_timeouts(&mut self) {
        self.retry_manager.check_timeouts(&mut self.job_store);
    }
}