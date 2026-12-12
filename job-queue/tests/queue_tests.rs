mod support;

#[cfg(test)]
mod tests {
    use super::support::TestDir;
    use job_queue::job::{Job, JobStatus};
    use job_queue::queue::QueueManager;

    #[test]
    fn test_job_creation() {
        let job_1 = Job::new(100, String::new());
        assert_eq!(job_1.id, 100);
        assert_eq!(job_1.payload, String::new());
        assert_eq!(job_1.attempts, 0);
        assert_eq!(job_1.taken_at, None);
        assert_eq!(job_1.taken_at_system, None);
        assert_eq!(job_1.status, JobStatus::Pending);
    }

    #[test]
    fn queue_manager_assigns_sequential_ids() {
        let dir = TestDir::new().unwrap();
        let mut manager = QueueManager::open(dir.path.to_str().unwrap()).unwrap();

        assert_eq!(manager.add("first".to_string()), 100);
        assert_eq!(manager.add("second".to_string()), 101);
    }

    #[test]
    fn queue_manager_returns_added_jobs_in_order() {
        let dir = TestDir::new().unwrap();
        let mut manager = QueueManager::open(dir.path.to_str().unwrap()).unwrap();
        let first_id = manager.add("first payload".to_string());
        let second_id = manager.add("second payload".to_string());

        let first = manager.take().expect("expected the first queued job");
        assert_eq!(first.id, first_id);
        assert_eq!(first.payload, "first payload");

        let second = manager.take().expect("expected the second queued job");
        assert_eq!(second.id, second_id);
        assert_eq!(second.payload, "second payload");
    }

    #[test]
    fn queue_manager_take_returns_none_when_empty() {
        let dir = TestDir::new().unwrap();
        let mut manager = QueueManager::open(dir.path.to_str().unwrap()).unwrap();
        assert!(manager.take().is_none());
    }

    #[test]
    fn queue_manager_confirms_an_active_job_only_once() {
        let dir = TestDir::new().unwrap();
        let mut manager = QueueManager::open(dir.path.to_str().unwrap()).unwrap();
        let id = manager.add("confirm me".to_string());
        let taken = manager.take().expect("expected a queued job");
        assert_eq!(taken.id, id);

        assert!(manager.confirm(id));
        assert!(!manager.confirm(id));
    }
}
