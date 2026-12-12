use super::{PersistenceManager, RecoveredQueue, invalid, number};
use crate::job::{Job, JobStatus};
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

enum LogEvent<'a> {
    Add(u64, &'a str),
    Take(u64, u8, SystemTime),
    Confirm(u64),
    Requeue(u64),
    Failed(u64),
}

impl<'a> LogEvent<'a> {
    fn parse(body: &'a str) -> io::Result<Self> {
        let fields: Vec<_> = body.splitn(3, '|').collect();
        match fields.as_slice() {
            // Only split the first two separators; an ADD payload can contain '|'.
            ["ADD", id, payload] => Ok(Self::Add(number(id)?, payload)),
            ["TAKE", id, rest] => {
                let (attempts, seconds) = rest
                    .split_once('|')
                    .ok_or_else(|| invalid("TAKE requires attempts and Unix seconds"))?;
                let time = UNIX_EPOCH
                    .checked_add(Duration::from_secs(number(seconds)?))
                    .ok_or_else(|| invalid("TAKE timestamp out of range"))?;
                Ok(Self::Take(number(id)?, number(attempts)?, time))
            }
            ["CONFIRM", id] => Ok(Self::Confirm(number(id)?)),
            ["REQUEUE", id] => Ok(Self::Requeue(number(id)?)),
            ["FAILED", id] => Ok(Self::Failed(number(id)?)),
            _ => Err(invalid("unknown event or wrong field count")),
        }
    }

    fn replay(self, state: &mut RecoveredQueue) -> io::Result<()> {
        let store = &mut state.job_store;
        let applied = match self {
            Self::Add(id, payload) => {
                if id != state.next_id {
                    return Err(invalid("ADD has an unexpected job ID"));
                }
                state.next_id = id
                    .checked_add(1)
                    .ok_or_else(|| invalid("job IDs exhausted"))?;
                store.insert(Job::new(id, payload.to_owned()));
                true
            }
            Self::Take(id, attempts, start) => {
                let mut job = store
                    .pending
                    .pop_front()
                    .ok_or_else(|| invalid("TAKE on an empty queue"))?;
                if job.id != id || job.attempts.checked_add(1) != Some(attempts) {
                    return Err(invalid("TAKE disagrees with FIFO order or attempt count"));
                }
                // Live take() reads today's clock. Replay must preserve the logged attempt.
                job.status = JobStatus::InProgress;
                job.attempts = attempts;
                job.taken_at_system = Some(start);
                store.in_progress.insert(id, job);
                true
            }
            Self::Confirm(id) => store.complete(id),
            Self::Requeue(id) => store.requeue(id),
            Self::Failed(id) => store.mark_failed(id),
        };
        if !applied {
            return Err(invalid("event targets a job that is not in progress"));
        }
        Ok(())
    }
}

impl PersistenceManager {
    pub fn append_event(&self, log_line: String) -> io::Result<()> {
        fs::create_dir_all(&self.file_path)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.file_path.join("queue.log"))?;
        let mut writer = BufWriter::new(file);
        writeln!(writer, "{log_line}")?;
        writer.flush()?;
        writer.get_ref().sync_all()
    }

    pub(crate) fn clear_log(&self) -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(self.file_path.join("queue.log"))?
            .sync_all()
        }

    pub(super) fn replay_log(&self, state: &mut RecoveredQueue) -> io::Result<()> {
        let log = match fs::read_to_string(self.file_path.join("queue.log")) {
            Ok(log) => log,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        if !log.is_empty() && !log.ends_with('\n') {
            return Err(invalid("queue.log ends with an incomplete record"));
        }
        let snapshot_event = state.last_event_id;
        let mut previous = 0;
        for (index, line) in log.split_terminator('\n').enumerate() {
            let context = |err| invalid(format!("queue.log line {}: {err}", index + 1));
            let (seq, body) = line
                .split_once('|')
                .ok_or_else(|| context(invalid("missing event ID")))?;
            let seq = number(seq).map_err(context)?;
            if seq <= previous {
                return Err(context(invalid("event ID repeated or restarted")));
            }
            previous = seq;
            state.log_records += 1;
            // The log can still contain events already included in the snapshot.
            // Replaying those transitions twice would change the recovered queue.
            if seq <= snapshot_event {
                continue;
            }
            if state.last_event_id.checked_add(1) != Some(seq) {
                return Err(context(invalid(format!(
                    "missing history before event {seq}"
                ))));
            }
            LogEvent::parse(body)
                .and_then(|event| event.replay(state))
                .map_err(context)?;
            state.last_event_id = seq;
        }
        Ok(())
    }
}
