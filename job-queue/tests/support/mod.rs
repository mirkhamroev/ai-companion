use std::sync::atomic::{AtomicUsize, Ordering};
use std::{env, fs, io, path::PathBuf, process};

pub struct TestDir {
    pub path: PathBuf,
}

impl TestDir {
    pub fn new() -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            // Tests run in parallel. Only clean up a directory this test actually created.
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("job-queue-test-{}-{id}", process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}
