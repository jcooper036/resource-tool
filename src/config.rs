use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// Optional `config.toml` in the state directory. Everything about where VMs live and what they may
/// cost sits here, never in the code.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub vm: VmConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VmConfig {
    pub project: Option<String>,
    pub zone: Option<String>,
    pub machine_type: String,
    pub image_family: String,
    pub image_project: String,
    pub disk_gb: u32,
    /// Longest lifetime `res vm create --ttl` accepts, such as `12h`.
    pub max_ttl: String,
    /// Spot VMs are cheaper and preemptible. `--no-spot` opts out per VM.
    pub spot: bool,
    /// Value of the `owner` label on every VM.
    pub owner: Option<String>,
    /// Service account the VM runs as. Give it only the access the job needs.
    pub service_account: Option<String>,
    pub network: Option<String>,
    pub subnet: Option<String>,
    /// Reach VMs through Identity-Aware Proxy and give them no public address.
    pub iap: bool,
    /// GPUs cost real money; `res vm create --gpu` is refused unless this is true.
    pub allow_gpu: bool,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            project: None,
            zone: None,
            machine_type: "e2-standard-4".to_string(),
            image_family: "debian-12".to_string(),
            image_project: "debian-cloud".to_string(),
            disk_gb: 50,
            max_ttl: "12h".to_string(),
            spot: true,
            owner: None,
            service_account: None,
            network: None,
            subnet: None,
            iap: false,
            allow_gpu: false,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }
}

/// Parses `90s`, `30m`, `4h`, `2d` into seconds.
pub fn parse_duration(raw: &str) -> Result<u64> {
    let raw = raw.trim();
    let split = raw.len().saturating_sub(1);
    let (digits, unit) = raw.split_at(split);
    let value: u64 = digits
        .parse()
        .with_context(|| format!("'{raw}' is not a duration like 30m, 4h or 2d"))?;
    let factor = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => bail!("'{raw}' is not a duration like 30m, 4h or 2d"),
    };
    Ok(value * factor)
}
