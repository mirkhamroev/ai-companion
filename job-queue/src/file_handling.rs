use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use crate::job::{Job, JobStatus, JobStore};

pub struct PersistenceManager {
    file_path: PathBuf
}

impl PersistenceManager {

    pub fn new(file_path: &str) -> Self {
        Self {
            file_path: PathBuf::from(file_path)
        }
    }
    pub fn save_snapshot(&self, next_id: u64, last_event: u64, store: JobStore) -> io::Result<()> {
        fs::create_dir_all(&self.file_path)?;
        let snapshot_path = self.file_path.join("queue.snapshot");
        let tmp_path = self.file_path.join("queue.tmp");
        let tmp_file = OpenOptions::new().create(true).append(true).open(&tmp_path)?;
        let mut tmp_writer = BufWriter::new(tmp_file);

        writeln!(tmp_writer, "NEXT_ID|{}", next_id)?;
        writeln!(tmp_writer, "LAST_EVENT_ID|{}", last_event)?;

        for job in store.pending {
            let _ = writeln!(tmp_writer, "{}", self.serialize(job))?;
        }
        for (_, job) in store.in_progress {
            let _ = writeln!(tmp_writer, "{}", self.serialize(job))?;
        }
        for job in store.failed {
            let _ = writeln!(tmp_writer, "{}", self.serialize(job))?;
        }


        tmp_writer.flush()?;
        tmp_writer.get_ref().sync_all()?;
        drop(tmp_writer);

        fs::rename(&tmp_path, &snapshot_path)?;
        Ok(())
    }

    pub fn load_snapshot() {

    }
    pub fn serialize(&self, job: Job) -> String {
        let status = match job.status {
            JobStatus::Pending => "PENDING",
            JobStatus::Completed => "COMPLETED",
            JobStatus::InProgress => "IN_PROGRESS",
            JobStatus::Failed => "FAILED",
        };
        // An empty timestamp means no active attempt. All other values are signed Unix nanoseconds.
        let timestamp = job.taken_at_system
            .map(|time| match time.duration_since(UNIX_EPOCH) {
                Ok(elapsed) => elapsed.as_nanos().to_string(),
                Err(before_epoch) => format!("-{}", before_epoch.duration().as_nanos()),
            })
            .unwrap_or_default();
        let payload = job.payload
            .replace('%', "%25")
            .replace('|', "%7C")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        format!("{status}|{}|{}|{timestamp}|{payload}", job.id, job.attempts)
    }
    pub fn deserialize() {

     }

    pub fn append_event(&self, log_line: String) -> io::Result<()> {
        fs::create_dir_all(&self.file_path)?;
        let log_path = self.file_path.join("queue.log");
        let log_file = OpenOptions::new().create(true).append(true).open(&log_path)?;
        let mut log_writer = BufWriter::new(log_file);

        writeln!(log_writer, "{}", format!("{}",log_line))?;
        log_writer.flush()?;
        log_writer.get_ref().sync_all()?;
        Ok(())
    }
}