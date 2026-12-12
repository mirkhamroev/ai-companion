use std::io;
use std::time::Duration;
use std::time::UNIX_EPOCH;

use crate::file_handling::PersistenceManager;
use crate::job::{Job, JobStore};
use crate::command::{Command, Response};
use crate::retry::RetryManager;

const MAX_LOG_RECORDS: usize = 25;

pub struct QueueManager {
    job_store: JobStore,
    retry_manager: RetryManager,
    file_manager: PersistenceManager,
    next_id: u64,
    last_event_id: u64,
    log_records: u64
}

impl QueueManager {
    // pub fn new() -> Self {
    //     Self {
    //         job_store: JobStore::default(),
    //         retry_manager: RetryManager::new(3, Duration::from_secs(10)),
    //         file_manager: PersistenceManager::new("data/"),
    //         next_id: 100,
    //         last_event_id: 0
    //     }
    //} 

    pub fn open(data_dir: &str) -> io::Result<Self> {

        let timeout = Duration::from_secs(10);
        let file_manager = PersistenceManager::new(data_dir);
        let recovered = file_manager.restore(timeout)?;

        let mut queue = Self {
            job_store: recovered.job_store,
            retry_manager: RetryManager::new(3, timeout),
            file_manager,
            next_id: recovered.next_id,
            last_event_id: recovered.last_event_id,
            log_records: recovered.log_records
        };

        queue.snapshot_if_needed()?;
        queue.check_timeouts()?;
        Ok(queue)
    }

    fn finish_event(&mut self, event_id: u64) -> io::Result<()> {
        self.last_event_id = event_id;
        self.log_records += 1;
        self.snapshot_if_needed()
    }

    fn snapshot_if_needed(&mut self) -> io::Result<()> {
        // Type casting with as u64
    if self.log_records > MAX_LOG_RECORDS as u64 {
        self.file_manager.save_snapshot(
            self.next_id,
            self.last_event_id,
            &self.job_store,
        )?;

        // If saving fails, ? returns above and the log stays intact.
        self.file_manager.clear_log()?;
        self.log_records = 0;
    }
    Ok(())
}

    // This function returns the response for our every request
    pub fn accept_command(&mut self, command: Command) -> Response {

        // self.check_timeouts().expect("Failed to persist timeout events!");
        let log_num = self.last_event_id + 1;

        // handle command using self.add(), self.take(), etc.
        match command {
            Command::ADD { payload } => {
                let id = self.add(payload.clone());
                self.file_manager.append_event(format!("{log_num}|ADD|{id}|{}", &payload)).unwrap();
                self.finish_event(log_num).expect("failed to finish CONFIRM");
                eprintln!("Job with ID : {id} has been added");
                Response::Add { id }
            },
            Command::CONFIRM { job_id } => {
                /*let is_confirmed = self.confirm(job_id);
                if is_confirmed {
                    self.file_manager.append_event(format!("{log_num}|CONFIRM|{job_id}")).unwrap();
                    self.last_event_id = log_num;
                }
                eprintln!("Job with ID:{job_id}, confirmed : {is_confirmed}");
                Response::Confirmed { job_id, success: is_confirmed }
                */

                if !self.job_store.in_progress.contains_key(&job_id) {
                    eprintln!("Job with ID:{job_id}, confirmed : false");
                    return Response::Confirmed { job_id, success: false };
                }
                self.file_manager.append_event(format!("{log_num}|CONFIRM|{job_id}"))
                    .expect("failed to persist CONFIRM");
                self.finish_event(log_num).expect("failed to finish CONFIRM");

                eprintln!("Job with ID:{job_id}, confirmed : {}", self.confirm(job_id));
                Response::Confirmed { job_id, success:  true}
            }
            Command::TAKE => {
                if let Some(job) = self.take() {

                    // Below code block needs also definition!

                    let timestamp = job.taken_at_system.expect("take() sets taken_at_system")
                                        .duration_since(UNIX_EPOCH)
                                        .unwrap()
                                        .as_secs();
    
                    self.file_manager.append_event(format!("{log_num}|TAKE|{}|{}|{}",job.id,job.attempts, timestamp)).unwrap();
                    self.finish_event(log_num).expect("failed to finish CONFIRM");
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

    pub fn check_timeouts(&mut self) -> io::Result<()> {
        let expired = self.retry_manager.check_timeouts(&self.job_store);

        for (job_id, can_retry) in expired {
            let event_id = self.last_event_id + 1;
            let event = if can_retry {"REQUEUE"} else {"FAILED"};

            self.file_manager.append_event(format!("{event_id}|{event}|{job_id}"))?;
            self.finish_event(event_id)?;

                if can_retry {
                    self.job_store.requeue(job_id);
                    eprintln!("Job with {}: EXPIRED", job_id);
                } else {
                    self.job_store.mark_failed(job_id);
                    eprintln!("Job with {}: FAILED: ", job_id);
                }
        }
        Ok(())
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


    // pub fn check_timeouts(&mut self) {
    //     self.retry_manager.check_timeouts(&mut self.job_store);
    // }
    
}