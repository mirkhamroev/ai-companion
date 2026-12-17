use super::{PersistenceManager, RecoveredQueue, invalid, number};
use crate::job::{Job, JobStatus, JobStore};
use std::borrow::Borrow;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn header(line: Option<&str>, expected: &str) -> io::Result<u64> {
    let line = match line {
        Some(s) => s,
        None => {
            return Err(invalid(format!("missing snapshot header {expected}")));
        }
    };

    let (key, value) = match line.split_once('|') {
        Some(pair) => pair,
        None => {
            return Err(invalid(format!("missing snapshot header {expected}")));
        }
    };

    if key != expected {
        return Err(invalid(format!("expected {expected}, found {key}")));
    }
    number::<u64>(value)
}

fn snapshot_time(raw: &str) -> io::Result<SystemTime> {

    // Snapshot timestamps are signed nanoseconds; legacy TAKE records use whole seconds.
    let nanos: u64 = number::<u64>(raw)?;

    UNIX_EPOCH
        .checked_add(Duration::from_nanos(nanos))
    //  As we can see above, .checked_add() function returns Option<SystemTime>
        .ok_or_else(|| invalid("snapshot timestamp out of range"))
    //  ""ok_or_else()"" function converts Option<SystemTime> into Result<SystemTime>!
}

fn snapshot_job(line: &str) -> io::Result<Job> {
    let fields: Vec<_> = line.split('|').collect();
    let [status, id, attempts, timestamp, payload] = fields.as_slice() else {
        return Err(invalid("snapshot job needs five fields"));
    };
    let attempts = number(attempts)?;
    let (status, taken_at_system) = match (*status, *timestamp) {
        ("PENDING", "") => (JobStatus::Pending, None),
        ("COMPLETED", "") if attempts > 0 => (JobStatus::Completed, None),
        ("FAILED", "") if attempts > 0 => (JobStatus::Failed, None),
        ("IN_PROGRESS", ts) if attempts > 0 && !ts.is_empty() => {
            (JobStatus::InProgress, Some(snapshot_time(ts)?))
        }
        _ => return Err(invalid("invalid snapshot status, attempts or timestamp")),
    };
    // Decode %25 last so an original literal "%7C" survives the round trip.
    let payload = payload
        .replace("%7C", "|")
        .replace("%0D", "\r")
        .replace("%0A", "\n")
        .replace("%25", "%");
    Ok(Job {
        id: number(id)?,
        payload,
        status,
        attempts,
        taken_at: None,
        taken_at_system,
    })
}

impl PersistenceManager {
    pub fn serialize(&self, job: impl Borrow<Job>) -> String {
        let job = job.borrow();
        let status = match job.status {
            JobStatus::Pending => "PENDING",
            JobStatus::InProgress => "IN_PROGRESS",
            JobStatus::Completed => "COMPLETED",
            JobStatus::Failed => "FAILED",
        };
        let timestamp = job
            .taken_at_system
            .map(|time| match time.duration_since(UNIX_EPOCH) {
                Ok(elapsed) => elapsed.as_nanos().to_string(),
                Err(before) => format!("-{}", before.duration().as_nanos()),
            })
            .unwrap_or_default();
        let payload = job
            .payload
            .replace('%', "%25")
            .replace('|', "%7C")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        format!("{status}|{}|{}|{timestamp}|{payload}", job.id, job.attempts)
    }

    pub fn save_snapshot(
        &self,
        next_id: u64,
        last_event: u64,
        store: impl Borrow<JobStore>,
    ) -> io::Result<()> {
        fs::create_dir_all(&self.file_path)?;
        let tmp = self.file_path.join("queue.tmp");
        // A previous crash may have left a partial temp file. Always start it from byte zero.
        let mut writer = BufWriter::new(File::create(&tmp)?);
        writeln!(writer, "NEXT_ID|{next_id}")?;
        writeln!(writer, "LAST_EVENT_ID|{last_event}")?;
        let store = store.borrow();
        for job in store
            .pending
            .iter()
            .chain(store.in_progress.values())
            .chain(&store.completed)
            .chain(&store.failed)
        {
            writeln!(writer, "{}", self.serialize(job))?;
        }
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);

        // Publish only a complete snapshot. A failed temp write leaves the old one intact.
        fs::rename(tmp, self.file_path.join("queue.snapshot"))?;
        #[cfg(unix)]
        File::open(&self.file_path)?.sync_all()?;
        Ok(())
    }

    pub fn load_snapshot(&self) -> io::Result<RecoveredQueue> {
        let mut state = RecoveredQueue {
            log_records: 0,
            job_store: JobStore::new(),
            next_id: 100,
            last_event_id: 0,
        };
        let text = match fs::read_to_string(self.file_path.join("queue.snapshot")) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(state),
            Err(e) => return Err(e),
        };
        if !text.ends_with('\n') {
            return Err(invalid("incomplete snapshot"));
        }
        let mut lines = text.lines();
        state.next_id = header(lines.next(), "NEXT_ID")?;
        state.last_event_id = header(lines.next(), "LAST_EVENT_ID")?;
        if state.next_id < 100 {
            return Err(invalid("invalid NEXT_ID"));
        }

        let mut seen = HashSet::new();
        for (index, line) in lines.enumerate() {
            let job = snapshot_job(line)
                .map_err(|e| invalid(format!("queue.snapshot line {}: {e}", index + 3)))?;
            if job.id < 100 || job.id >= state.next_id || !seen.insert(job.id) {
                return Err(invalid(format!(
                    "queue.snapshot line {}: duplicate or out-of-range job ID {}",
                    index + 3,
                    job.id
                )));
            }
            match job.status {
                JobStatus::Pending => state.job_store.pending.push_back(job),
                JobStatus::InProgress => {
                    state.job_store.in_progress.insert(job.id, job);
                }
                JobStatus::Completed => state.job_store.completed.push(job),
                JobStatus::Failed => state.job_store.failed.push(job),
            }
        }
        Ok(state)
    }
}
