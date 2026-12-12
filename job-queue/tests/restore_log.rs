use job_queue::file_handling::PersistenceManager;
use std::{env, fs, io, process, time::Duration};

#[test]
fn restores_one_log_before_server_startup() -> io::Result<()> {
    let directory = env::temp_dir().join(format!("job-queue-restore-test-{}", process::id()));
    fs::create_dir(&directory)?;
    let log = directory.join("queue.log");
    fs::write(
        &log,
        concat!(
            "1|ADD|100|first\n",
            "2|ADD|101|second\n",
            "3|TAKE|100|1|42\n",
            "4|CONFIRM|100\n",
            "5|TAKE|101|1|43\n",
            "6|REQUEUE|101\n",
            "7|TAKE|101|2|44\n",
        ),
    )?;

    let timeout = Duration::from_secs(10);
    let restored = PersistenceManager::new(directory.to_str().unwrap()).restore(timeout)?;
    fs::remove_file(log)?;
    fs::remove_dir(directory)?;

    assert_eq!((restored.next_id, restored.last_event_id), (102, 7));
    assert!(restored.job_store.pending.is_empty());
    assert_eq!(restored.job_store.completed[0].id, 100);
    let active = &restored.job_store.in_progress[&101];
    assert_eq!(active.attempts, 2);
    assert!(active.taken_at.unwrap().elapsed() >= timeout);
    Ok(())
}
