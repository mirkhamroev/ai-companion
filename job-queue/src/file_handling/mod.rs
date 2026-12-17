mod logs;
mod snapshot;

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::job::JobStore;

pub struct PersistenceManager {
    file_path: PathBuf,
}

pub struct RecoveredQueue {
    pub job_store: JobStore,
    pub next_id: u64,
    pub last_event_id: u64,
    pub log_records: u64
}

impl PersistenceManager {
    pub fn new(directory: impl AsRef<Path>) -> Self {
        Self {
            file_path: directory.as_ref().to_owned(),
        }
    }

    pub fn restore(&self, timeout: Duration) -> io::Result<RecoveredQueue> {
        let mut state = self.load_snapshot()?;
        self.replay_log(&mut state)?;

        // Instant is local to this process. Rebuild timers only for claims still active
        // after replay, so an old TAKE followed by CONFIRM cannot expire a second time.
        let wall_now = SystemTime::now();
        let mono_now = Instant::now();

        for job in state.job_store.in_progress.values_mut() {
            let start = job
                .taken_at_system
                .ok_or_else(|| invalid("missing TAKE timestamp"))?;

            // A backwards wall-clock jump makes the age uncertain. Expire the claim
            // under the existing retry policy instead of granting it an unbounded lease.


            let age = wall_now
                .duration_since(start)
                .unwrap_or(timeout)
                .min(timeout);

            job.taken_at = Some(
                mono_now
                    .checked_sub(age)
                    .ok_or_else(|| invalid("cannot reconstruct timeout clock"))?,
            );
        }

        Ok(state)

    }
}


    //.  Into<String> is need, because it accepts both """String and &str""" types,
    //.  we do not need to think about the type!
    //.                     |
    //.                     \/
fn invalid(message: impl Into<String>) -> io::Error {
    //  This specifies the type of the error, and String which is owned.
    //                          /\
    //                           |
    io::Error::new(io::ErrorKind::InvalidData, message.into())
    // io::Error::new() requires two variables to generate the variable!
}

    // number() function can use type annotation in this form. number::<data_type>()
fn number<T: std::str::FromStr>(text: &str) -> io::Result<T> {
    text.parse()
        .map_err(|_| invalid(format!("invalid number: {text:?}")))
    //            |
    //           \/
    // "|_|" this statement helps to ignore the original error, and implement our custom error variable
}
