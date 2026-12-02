use std::collections::BTreeMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::commands::Ctx;
use crate::exec::{Cmd, stderr_text, stdout_text};
use crate::spec::{Kind, Resource};

const GCLOUD_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize)]
pub struct Probe {
    /// `self`, `up`, `down`, `stopped`, `missing` or `error`.
    pub state: &'static str,
    pub detail: String,
}

impl Probe {
    fn new(state: &'static str, detail: impl Into<String>) -> Self {
        Self {
            state,
            detail: detail.into(),
        }
    }

    /// Usable right now: this machine, or reachable.
    pub fn usable(&self) -> bool {
        matches!(self.state, "self" | "up")
    }
}

/// Names this machine goes by. `RES_HOSTNAME` overrides detection.
pub fn local_hostnames() -> Vec<String> {
    if let Ok(name) = std::env::var("RES_HOSTNAME") {
        return vec![name.to_lowercase()];
    }
    let mut names = Vec::new();
    if cfg!(target_os = "macos")
        && let Ok(out) = Cmd::new("scutil").args(["--get", "LocalHostName"]).output()
        && out.status.success()
    {
        names.push(stdout_text(&out));
    }
    if let Ok(out) = Cmd::new("hostname").output()
        && out.status.success()
    {
        let full = stdout_text(&out);
        if let Some(short) = full.split('.').next() {
            names.push(short.to_string());
        }
        names.push(full);
    }
    let mut names: Vec<String> = names
        .into_iter()
        .filter(|n| !n.is_empty())
        .map(|n| n.to_lowercase())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// The host resource whose `hostnames` include one of this machine's names.
pub fn find_self(resources: &[Resource]) -> Option<String> {
    let local = local_hostnames();
    resources
        .iter()
        .filter(|r| r.kind == Kind::Host)
        .find(|r| {
            r.hostnames
                .iter()
                .any(|h| local.contains(&h.to_lowercase()))
        })
        .map(|r| r.name.clone())
}

/// Space on the volume holding a host's home directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Disk {
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl Disk {
    pub fn summary(&self) -> String {
        let gb = |bytes: u64| bytes as f64 / 1e9;
        let used = 100 - (self.free_bytes * 100).checked_div(self.total_bytes).unwrap_or(0);
        format!(
            "{:.0} GB free of {:.0} GB ({used}% used)",
            gb(self.free_bytes),
            gb(self.total_bytes)
        )
    }
}

/// Parses POSIX `df -Pk` output (1024-byte blocks) for one filesystem.
pub fn parse_df(output: &str) -> Option<Disk> {
    let fields: Vec<&str> = output.lines().nth(1)?.split_whitespace().collect();
    let total: u64 = fields.get(1)?.parse().ok()?;
    let free: u64 = fields.get(3)?.parse().ok()?;
    (total > 0).then_some(Disk {
        total_bytes: total * 1024,
        free_bytes: free * 1024,
    })
}

/// Free space on a host, measured where the host is. `None` for buckets and VMs, and for a host that does not answer.
pub fn disk_usage(ctx: &Ctx, resource: &Resource) -> Option<Disk> {
    if resource.kind != Kind::Host {
        return None;
    }
    let script = "df -Pk \"$HOME\"";
    let cmd = if ctx.self_name.as_deref() == Some(resource.name.as_str()) {
        Cmd::new("sh").args(["-c", script])
    } else {
        crate::transfer::ssh_cmd(resource, script)
    };
    let out = cmd.output_timeout(Duration::from_secs(12)).ok()?;
    out.status
        .success()
        .then(|| parse_df(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

pub fn tcp_check(address: &str, port: u16, timeout: Duration) -> std::result::Result<(), String> {
    let addrs = (address, port)
        .to_socket_addrs()
        .map_err(|e| format!("cannot resolve {address}: {e}"))?;
    let mut last = format!("no address for {address}");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(_) => return Ok(()),
            Err(e) => last = format!("{addr}: {e}"),
        }
    }
    Err(last)
}

pub fn probe(ctx: &Ctx, resource: &Resource) -> Probe {
    match resource.kind {
        Kind::Host => probe_host(ctx, resource),
        Kind::Bucket => probe_bucket(resource),
        Kind::Vm => probe_vm(resource),
    }
}

fn probe_host(ctx: &Ctx, resource: &Resource) -> Probe {
    if ctx.self_name.as_deref() == Some(resource.name.as_str()) {
        return Probe::new("self", "this machine");
    }
    let address = resource.address.as_deref().unwrap_or_default();
    let port = resource.port.unwrap_or(22);
    match tcp_check(address, port, Duration::from_secs(3)) {
        Ok(()) => Probe::new("up", format!("{address}:{port} accepts connections")),
        Err(why) => Probe::new(
            "down",
            format!("{why} (asleep, offline, or its network client is not running?)"),
        ),
    }
}

fn probe_bucket(resource: &Resource) -> Probe {
    let cmd = Cmd::new("gcloud").args([
        "storage",
        "buckets",
        "describe",
        resource.bucket_uri(),
        "--format=value(name)",
    ]);
    match cmd.output_timeout(GCLOUD_TIMEOUT) {
        Ok(out) if out.status.success() => Probe::new("up", "bucket readable"),
        Ok(out) => {
            let why = stderr_text(&out);
            if why.contains("404") || why.contains("not found") {
                Probe::new("missing", first_line(&why))
            } else {
                Probe::new("error", first_line(&why))
            }
        }
        Err(e) => Probe::new("error", format!("{e:#}")),
    }
}

fn probe_vm(resource: &Resource) -> Probe {
    match vm_describe(resource) {
        Ok(Some(info)) => match info.status.as_str() {
            "RUNNING" => Probe::new("up", "RUNNING"),
            "TERMINATED" | "STOPPED" | "SUSPENDED" => Probe::new("stopped", info.status),
            other => Probe::new("down", other.to_string()),
        },
        Ok(None) => Probe::new("missing", "instance not found"),
        Err(e) => Probe::new("error", format!("{e:#}")),
    }
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().to_string()
}

#[derive(Debug, Clone)]
pub struct VmInfo {
    pub status: String,
    /// Public address when there is one, else the internal one.
    pub ip: Option<String>,
    pub labels: BTreeMap<String, String>,
}

/// `None` when the instance does not exist.
pub fn vm_describe(resource: &Resource) -> Result<Option<VmInfo>> {
    let cmd = Cmd::new("gcloud").args([
        "compute",
        "instances",
        "describe",
        resource.instance.as_deref().unwrap_or_default(),
        "--project",
        resource.project.as_deref().unwrap_or_default(),
        "--zone",
        resource.zone.as_deref().unwrap_or_default(),
        "--format=json",
    ]);
    let out = cmd.output_timeout(GCLOUD_TIMEOUT)?;
    if !out.status.success() {
        let why = stderr_text(&out);
        if why.contains("was not found") || why.contains("notFound") {
            return Ok(None);
        }
        bail!("{}", first_line(&why));
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let nic = &json["networkInterfaces"][0];
    let ip = nic["accessConfigs"][0]["natIP"]
        .as_str()
        .or_else(|| nic["networkIP"].as_str())
        .map(str::to_string);
    let labels = json["labels"]
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(VmInfo {
        status: json["status"].as_str().unwrap_or("UNKNOWN").to_string(),
        ip,
        labels,
    }))
}
