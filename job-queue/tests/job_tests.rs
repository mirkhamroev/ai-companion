#[cfg(test)]
mod job_store_tests {
    use job_queue::job::{Job, JobStatus, JobStore};

    // Creating data to initialize the jobs
    const SAMPLE_JOBS: [(u64, &str); 5] = [
        (100, "I am process 100!"),
        (101, "I am process 101!"),
        (102, "I am process 102!"),
        (103, "I am process 103!"),
        (104, "I am process 104!"),
    ];

    fn make_job(id: u64, payload: &str) -> Job {
        Job::new(id, payload.to_string())
    }

    fn store_with_sample_jobs() -> JobStore {
        let mut store = JobStore::new();
        for (id, payload) in SAMPLE_JOBS {
            store.insert(make_job(id, payload));
        }
        // Below store variable contains 5 jobs
        store
    }

    #[test]
    fn insert_adds_a_pending_job() {
        let mut store = JobStore::new();
        let job = make_job(100, "first job");

        store.insert(job.clone());

        assert_eq!(store.pending.len(), 1);
        assert_eq!(store.pending.front(), Some(&job));
    }

    #[test]
    fn take_returns_none_when_empty() {
        let mut store = JobStore::new();

        assert!(store.take().is_none());
        assert!(store.in_progress.is_empty());
    }

    #[test]
    fn take_moves_job_to_in_progress_and_updates_attempt() {
        let mut store = JobStore::new();
        store.insert(make_job(100, "first job"));

        let taken = store.take().expect("expected a queued job");

        assert_eq!(taken.status, JobStatus::InProgress);
        assert!(taken.taken_at.is_some());
        assert!(taken.taken_at_system.is_some());
        assert_eq!(taken.attempts, 1);
        assert_eq!(store.in_progress.get(&taken.id), Some(&taken));

        assert!(store.pending.is_empty());
    }

    #[test]
    fn take_preserves_fifo_order() {
        let mut store = store_with_sample_jobs();

        // iterates through all samples and takes them
        for (expected_id, expected_payload) in SAMPLE_JOBS {
            let taken = store.take().expect("expected a queued job");
            assert_eq!(taken.id, expected_id);
            assert_eq!(taken.payload, expected_payload);
        }
        // Store become empty, so it returns None
        assert!(store.take().is_none());
    }

    #[test]
    fn complete_moves_an_active_job_to_completed() {
        let mut store = JobStore::new();
        store.insert(make_job(100, "first job"));
        let taken = store.take().expect("expected a queued job");

        assert!(store.complete(taken.id));
        // store.complete(taken.id) returns False for completing already completed task
        assert!(!store.complete(taken.id));
        // Checks for existence of job with the id of alerady completed job
        // It returns also False
        assert!(!store.in_progress.contains_key(&taken.id));
        assert_eq!(store.completed.len(), 1);
        assert_eq!(store.completed[0].status, JobStatus::Completed);
        assert_eq!(store.completed[0].taken_at, None);
        assert_eq!(store.completed[0].taken_at_system, None);
    }

    #[test]
    fn requeue_returns_an_active_job_to_the_back_of_pending() {
        let mut store = store_with_sample_jobs();
        let taken = store.take().expect("expected the first queued job");

        assert!(store.requeue(taken.id));
        // Checking for second time requeuing
        assert!(!store.requeue(taken.id));
        // Requeued job should not exist in in_progress HashMap
        assert!(!store.in_progress.contains_key(&taken.id));

        let requeued = store.pending.back().expect("expected the requeued job");
        assert_eq!(requeued.id, taken.id);
        assert_eq!(requeued.status, JobStatus::Pending);
        assert_eq!(requeued.taken_at, None);
        assert_eq!(requeued.taken_at_system, None);
        assert_eq!(requeued.attempts, taken.attempts);

        let next = store.take().expect("expected the next queued job");
        // Checking automatic increamenting job ids!
        assert_eq!(next.id, SAMPLE_JOBS[1].0);
    }

    #[test]
    fn taking_a_requeued_job_starts_a_second_attempt() {
        let mut store = JobStore::new();
        store.insert(make_job(100, "retry me"));
        let first = store.take().unwrap();
        assert!(store.requeue(first.id));

        let second = store.take().unwrap();
        assert_eq!(second.attempts, 2);
        assert!(second.taken_at.is_some());
        assert!(second.taken_at_system.is_some());
        assert_eq!(store.in_progress.get(&first.id), Some(&second));
    }

    #[test]
    fn serialization_preserves_the_wall_clock_and_payload_in_one_record() {
        use job_queue::file_handling::PersistenceManager;
        use std::time::{Duration, UNIX_EPOCH};

        let persistence = PersistenceManager::new(std::env::temp_dir());
        let job = make_job(100, "a|b%\r\nc");
        assert_eq!(persistence.serialize(job.clone()), "PENDING|100|0||a%7Cb%25%0D%0Ac");

        let mut store = JobStore::new();
        store.insert(job);
        let mut taken = store.take().unwrap();
        taken.taken_at_system = Some(UNIX_EPOCH + Duration::from_nanos(123));
        assert_eq!(persistence.serialize(taken), "IN_PROGRESS|100|1|123|a%7Cb%25%0D%0Ac");
    }

    #[test]
    fn mark_failed_moves_an_active_job_to_failed() {
        let mut store = JobStore::new();
        store.insert(make_job(100, "first job"));
        let taken = store.take().expect("expected a queued job");

        assert!(store.mark_failed(taken.id));
        //Check for second time failing the same job
        assert!(!store.mark_failed(taken.id));
        //Check the state of in_progress
        assert!(!store.in_progress.contains_key(&taken.id));
        assert_eq!(store.failed.len(), 1);
        assert_eq!(store.failed[0].status, JobStatus::Failed);
        assert_eq!(store.failed[0].taken_at, None);
        assert_eq!(store.failed[0].taken_at_system, None);
    }
}
