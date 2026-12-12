mod support;

use job_queue::{
    command::Command,
    file_handling::PersistenceManager,
    job::{Job, JobStore},
    queue::QueueManager,
};
use std::{
    fs, io,
    time::{Duration, UNIX_EPOCH},
};
use support::TestDir;

const TIMEOUT: Duration = Duration::from_secs(10);
const LOG_LIMIT: usize = 25; // Current queue setting. The next record triggers a snapshot.

#[test]
fn empty_directory_restores_a_new_queue() -> io::Result<()> {
    let dir = TestDir::new()?;
    let state = PersistenceManager::new(&dir.path).restore(TIMEOUT)?;
    assert_eq!(
        (state.next_id, state.last_event_id, state.log_records),
        (100, 0, 0)
    );
    assert!(state.job_store.pending.is_empty());
    Ok(())
}

#[test]
fn append_event_keeps_both_records_and_their_payloads() -> io::Result<()> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    files.append_event("1|ADD|100|first".into())?;
    files.append_event("2|ADD|101|send|email".into())?;

    assert_eq!(
        fs::read_to_string(dir.path.join("queue.log"))?,
        "1|ADD|100|first\n2|ADD|101|send|email\n"
    );
    let state = files.restore(TIMEOUT)?;
    assert_eq!(state.log_records, 2);
    assert_eq!(state.job_store.pending[1].payload, "send|email");
    Ok(())
}

#[test]
fn snapshot_round_trip_preserves_all_four_states_and_fifo_order() -> io::Result<()> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    let mut store = JobStore::new();
    for id in 100..105 {
        store.insert(Job::new(id, format!("job {id}")));
    }
    let done = store.take().unwrap();
    assert!(store.complete(done.id));
    let failed = store.take().unwrap();
    assert!(store.mark_failed(failed.id));
    let active = store.take().unwrap();
    store.pending[0].payload = "a|b%7C\r\n".into();

    files.save_snapshot(105, 10, &store)?;
    let saved = fs::read_to_string(dir.path.join("queue.snapshot"))?;
    assert!(saved.starts_with("NEXT_ID|105\nLAST_EVENT_ID|10\n"));
    assert!(saved.contains("PENDING|103|0||a%7Cb%257C%0D%0A\n"));

    let state = files.load_snapshot()?;
    assert_eq!((state.next_id, state.last_event_id), (105, 10));
    assert_eq!(state.job_store.pending, store.pending);
    assert_eq!(state.job_store.completed, store.completed);
    assert_eq!(state.job_store.failed, store.failed);
    // The wall clock is persisted; restore() rebuilds the process-local Instant later.
    let mut expected = active;
    expected.taken_at = None;
    assert_eq!(
        state.job_store.in_progress.get(&expected.id),
        Some(&expected)
    );
    Ok(())
}

#[test]
fn failed_save_preserves_the_previous_snapshot() -> io::Result<()> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    let mut store = JobStore::new();
    files.save_snapshot(100, 0, &store)?;
    let snapshot = dir.path.join("queue.snapshot");
    let original = fs::read(&snapshot)?;

    // A directory at the temp-file path makes the next save fail on any account.
    fs::create_dir(dir.path.join("queue.tmp"))?;
    store.insert(Job::new(100, "new job".into()));
    assert!(files.save_snapshot(101, 1, &store).is_err());
    assert_eq!(fs::read(snapshot)?, original);
    Ok(())
}

#[test]
fn restore_skips_snapshotted_events_and_applies_the_newer_log() -> io::Result<()> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    let mut store = JobStore::new();
    store.insert(Job::new(100, "first".into()));
    files.save_snapshot(101, 1, &store)?;

    // A crash after the snapshot rename can leave event 1 in both files.
    files.append_event("1|ADD|100|first".into())?;
    files.append_event("2|TAKE|100|1|42".into())?;
    files.append_event("3|CONFIRM|100".into())?;
    let state = files.restore(TIMEOUT)?;
    assert_eq!((state.last_event_id, state.log_records), (3, 3));
    assert!(state.job_store.pending.is_empty());
    assert_eq!(state.job_store.completed.len(), 1);
    assert_eq!(state.job_store.completed[0].id, 100);
    Ok(())
}

#[test]
fn restore_rejects_an_unfinished_log_line() -> io::Result<()> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    fs::write(dir.path.join("queue.log"), "1|ADD|100|first\n2|TA")?;
    let error = files
        .restore(TIMEOUT)
        .err()
        .expect("incomplete record was accepted");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    Ok(())
}

#[test]
fn load_snapshot_rejects_duplicate_job_ids() -> io::Result<()> {
    let dir = TestDir::new()?;
    fs::write(
        dir.path.join("queue.snapshot"),
        "NEXT_ID|101\nLAST_EVENT_ID|3\nPENDING|100|0||first\nCOMPLETED|100|1||first\n",
    )?;
    let error = PersistenceManager::new(&dir.path)
        .load_snapshot()
        .err()
        .expect("duplicate ID was accepted");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    Ok(())
}

#[test]
fn rotation_clears_old_records_and_continues_the_event_sequence() -> io::Result<()> {
    let dir = TestDir::new()?;
    let mut queue = QueueManager::open(dir.path.to_str().unwrap())?;
    for _ in 0..LOG_LIMIT + 2 {
        queue.accept_command(Command::ADD {
            payload: "work".into(),
        });
    }

    // At the current limit, event 26 is in the snapshot and 27 starts the new log.
    let files = PersistenceManager::new(&dir.path);
    let checkpoint = files.load_snapshot()?;
    assert_eq!(checkpoint.last_event_id, LOG_LIMIT as u64 + 1);
    assert_eq!(checkpoint.job_store.pending.len(), LOG_LIMIT + 1);
    let log = fs::read_to_string(dir.path.join("queue.log"))?;
    assert_eq!(
        log,
        format!(
            "{}|ADD|{}|work\n",
            checkpoint.last_event_id + 1,
            checkpoint.next_id
        )
    );
    Ok(())
}

#[test]
fn confirmation_that_triggers_rotation_survives_restart() -> io::Result<()> {
    let dir = TestDir::new()?;
    let mut queue = QueueManager::open(dir.path.to_str().unwrap())?;
    for _ in 1..LOG_LIMIT {
        queue.accept_command(Command::ADD {
            payload: "work".into(),
        });
    }
    queue.accept_command(Command::TAKE);
    let log = dir.path.join("queue.log");
    assert_eq!(fs::read_to_string(&log)?.lines().count(), LOG_LIMIT);
    assert!(!dir.path.join("queue.snapshot").exists());

    // CONFIRM is the first event beyond the limit. After truncation its only copy is the snapshot.
    queue.accept_command(Command::CONFIRM { job_id: 100 });
    assert!(fs::read(&log)?.is_empty());
    let state = PersistenceManager::new(&dir.path).restore(TIMEOUT)?;
    assert_eq!(state.last_event_id, LOG_LIMIT as u64 + 1);
    assert!(
        state.job_store.completed.iter().any(|job| job.id == 100),
        "the snapshot must include the confirmation that triggered rotation"
    );
    Ok(())
}

// Restore one expired claim with a full log so its timeout decision becomes the snapshot boundary.
fn rotate_on_timeout(attempts: u8) -> io::Result<JobStore> {
    let dir = TestDir::new()?;
    let files = PersistenceManager::new(&dir.path);
    let mut store = JobStore::new();
    store.insert(Job::new(100, "expired".into()));
    store.take().unwrap();
    let job = store.in_progress.get_mut(&100).unwrap();
    job.attempts = attempts;
    job.taken_at_system = Some(UNIX_EPOCH);
    // Before the snapshot there was one ADD, one TAKE per attempt, and a REQUEUE between attempts.
    let snapshot_id = 2 * u64::from(attempts);
    files.save_snapshot(101, snapshot_id, &store)?;
    for n in 1..=LOG_LIMIT as u64 {
        files.append_event(format!("{}|ADD|{}|pending", snapshot_id + n, 100 + n))?;
    }
    QueueManager::open(dir.path.to_str().unwrap())?;
    assert!(fs::read(dir.path.join("queue.log"))?.is_empty());
    Ok(files.restore(TIMEOUT)?.job_store)
}

#[test]
fn requeue_that_triggers_rotation_survives_restart() -> io::Result<()> {
    let store = rotate_on_timeout(1)?;
    assert_eq!(store.pending.back().map(|job| job.id), Some(100));
    Ok(())
}

#[test]
fn failure_that_triggers_rotation_survives_restart() -> io::Result<()> {
    let store = rotate_on_timeout(4)?;
    assert!(store.failed.iter().any(|job| job.id == 100));
    Ok(())
}
