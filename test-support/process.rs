use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// File captures avoid pipe-capacity deadlocks; this guard always reaps its child.
pub struct TestChild {
    pub child: Child,
    stdout: File,
    stderr: File,
}

impl TestChild {
    pub fn spawn(command: &mut Command) -> Self {
        let stdout = tempfile::tempfile().expect("create child stdout capture");
        let stderr = tempfile::tempfile().expect("create child stderr capture");
        let child = command
            .stdout(Stdio::from(stdout.try_clone().unwrap()))
            .stderr(Stdio::from(stderr.try_clone().unwrap()))
            .spawn()
            .unwrap_or_else(|error| panic!("start test child {command:?}: {error}"));
        Self {
            child,
            stdout,
            stderr,
        }
    }

    pub fn wait_output(&mut self, contract: &str) -> Output {
        self.wait_output_for(contract, Duration::from_secs(5))
    }

    pub fn wait_output_for(&mut self, contract: &str, timeout: Duration) -> Output {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("poll test child") {
                return Output {
                    status,
                    stdout: Self::read(&mut self.stdout),
                    stderr: Self::read(&mut self.stderr),
                };
            }
            if Instant::now() >= deadline {
                let kill_result = self.child.kill();
                let status = self.child.wait().expect("reap timed-out test child");
                panic!(
                    "{contract}: child exceeded {timeout:?} deadline; kill={kill_result:?}, status={status}, stdout={}, stderr={}",
                    String::from_utf8_lossy(&Self::read(&mut self.stdout)),
                    String::from_utf8_lossy(&Self::read(&mut self.stderr))
                );
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn read(file: &mut File) -> Vec<u8> {
        file.seek(SeekFrom::Start(0)).expect("rewind child capture");
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).expect("read child capture");
        bytes
    }
}

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
