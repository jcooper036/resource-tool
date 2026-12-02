#![allow(dead_code)] // each test binary uses a different part of this harness

use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use tempfile::TempDir;

/// Stand-ins for `ssh`, `scp` and `gcloud` that record their arguments and answer from environment
/// variables, so transfer and VM logic runs without a network or a cloud account.
const SHIM: &str = r#"#!/bin/sh
name=$(basename "$0")
echo "$name $*" >> "$SHIM_LOG"
case "$name" in
  ssh)
    case "$*" in
      *"test -e"*) exit "${SHIM_TEST_E:-1}" ;;
      *"df -Pk"*) printf 'Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/x 1000000 400000 600000 40%% /\n'; exit 0 ;;
      *sha256sum*) echo "${SHIM_SHA:-0000000000000000000000000000000000000000000000000000000000000000}  file"; exit 0 ;;
      *) exit "${SHIM_SSH_EXIT:-0}" ;;
    esac ;;
  gcloud)
    case "$*" in
      "storage ls"*)
        if [ -n "$SHIM_GS_EXISTS" ]; then echo "$*"; exit 0; fi
        echo "ERROR: One or more URLs matched no objects." >&2; exit 1 ;;
      "compute instances list"*) echo "${SHIM_LIST:-[]}"; exit 0 ;;
      "compute instances describe"*)
        if [ -n "$SHIM_DESCRIBE" ]; then echo "$SHIM_DESCRIBE"; exit 0; fi
        echo "ERROR: The resource was not found" >&2; exit 1 ;;
    esac ;;
esac
exit 0
"#;

pub struct Env {
    pub home: TempDir,
    bin: TempDir,
    log: PathBuf,
    extra_env: Vec<(String, String)>,
}

pub fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

impl Env {
    pub fn new() -> Self {
        let home = TempDir::new().unwrap();
        let bin = TempDir::new().unwrap();
        for tool in ["ssh", "scp", "gcloud"] {
            let path = bin.path().join(tool);
            fs::write(&path, SHIM).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let log = home.path().join("shim.log");
        Self {
            home,
            bin,
            log,
            extra_env: vec![("RES_HOSTNAME".into(), "test-box".into())],
        }
    }

    pub fn set_env(&mut self, key: &str, value: &str) {
        self.extra_env.retain(|(k, _)| k != key);
        self.extra_env.push((key.to_string(), value.to_string()));
    }

    pub fn res(&self, args: &[&str]) -> Output {
        let path = format!(
            "{}:{}",
            self.bin.path().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_res"));
        cmd.env("RES_HOME", self.home.path())
            .env("PATH", path)
            .env("SHIM_LOG", &self.log)
            .args(args);
        for (key, value) in &self.extra_env {
            cmd.env(key, value);
        }
        cmd.output().unwrap()
    }

    pub fn res_ok(&self, args: &[&str]) -> String {
        let out = self.res(args);
        assert!(out.status.success(), "res {args:?} failed: {}", stderr(&out));
        stdout(&out)
    }

    /// Everything the shims were asked to run, one line per call.
    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// Registers this machine ("test-box") and a peer host listening on `port`.
    pub fn add_hosts(&self, peer_port: u16) {
        self.res_ok(&["add", "box", "--kind", "host", "--address", "localhost", "--hostname", "test-box"]);
        self.res_ok(&[
            "add", "peer", "--kind", "host", "--address", "127.0.0.1", "--user", "tester",
            "--port", &peer_port.to_string(),
        ]);
    }

    pub fn add_bucket(&self) {
        self.res_ok(&["add", "shared", "--kind", "bucket", "--uri", "gs://example-shared", "--default"]);
    }

    pub fn write_config(&self, text: &str) {
        fs::write(self.home.path().join("config.toml"), text).unwrap();
    }
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
