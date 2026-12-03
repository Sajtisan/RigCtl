use std::{
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::process::TestChild;

pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub socket: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let runtime = dir.path().join("runtime");
        fs::create_dir_all(runtime.join("rigctl")).unwrap();
        let socket = runtime.join("rigctl/rigctld.sock");
        Self { dir, socket }
    }

    pub fn command<I, S>(&self, args: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rigctl"));
        command
            .args(args)
            .env("HOME", self.dir.path().join("home"))
            .env("XDG_CONFIG_HOME", self.dir.path().join("config"))
            .env("XDG_STATE_HOME", self.dir.path().join("state"))
            .env("XDG_RUNTIME_DIR", self.dir.path().join("runtime"));
        command
    }

    pub fn run<I, S>(&self, args: I) -> Output
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        TestChild::spawn(&mut self.command(args)).wait_output("CLI process")
    }

    pub fn exchange(&self, args: &[&str], reply: Option<&str>, stall: bool) -> Output {
        let listener = UnixListener::bind(&self.socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut child = TestChild::spawn(&mut self.command(args));
        let deadline = Instant::now() + Duration::from_secs(4);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "CLI did not connect");
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("accept fake peer: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut stream = BufReader::new(stream);
        let mut line = String::new();
        assert!(stream.read_line(&mut line).unwrap() > 0);
        assert_eq!(
            serde_json::from_str::<Value>(&line).unwrap(),
            json!({"id":1,"version":1,"type":"request","method":"system.status","params":{}})
        );
        if let Some(reply) = reply {
            writeln!(stream.get_mut(), "{reply}").unwrap();
        }
        if !stall {
            drop(stream);
            child.wait_output("CLI fake peer")
        } else {
            let output = child.wait_output_for("CLI timeout", Duration::from_secs(8));
            let mut byte = [0];
            assert_eq!(
                stream.read(&mut byte).expect("read after CLI exit"),
                0,
                "CLI kept the stalled transaction open"
            );
            output
        }
    }
}

pub fn status() -> Value {
    json!({
        "daemon":{"version":"0.1.0","protocol_version":1,"uptime_ms":0,"future":true},
        "configuration":{"state":"not_loaded","error":null,"profile_references":null},
        "subsystems":{"mouse":{"state":"not_implemented"},"keyboard":{"state":"disabled_pending_research"},
            "audio_eq":{"state":"not_implemented"},"crusher_anc2":{"state":"disabled_pending_research"}},
        "future":{"added":true}
    })
}

pub fn success(result: &Value) -> String {
    json!({"version":1,"type":"response","id":1,"status":"ok","result":result}).to_string()
}
