use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// Optional `config.toml` in the state directory. Everything about where VMs live and what they may
/// cost sits here, never in the code.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Settings shared by every VM.
    pub vm: VmConfig,
    /// What may be created: `[pool.<name>]` says how many VMs of one shape may exist at once.
    pub pool: BTreeMap<String, PoolConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VmConfig {
    pub project: Option<String>,
    pub zone: Option<String>,
    pub image_family: String,
    pub image_project: String,
    /// Value of the `owner` label on every VM.
    pub owner: Option<String>,
    /// Service account the VM runs as. Give it only the access the job needs.
    pub service_account: Option<String>,
    pub network: Option<String>,
    pub subnet: Option<String>,
    /// Reach VMs through Identity-Aware Proxy and give them no public address.
    pub iap: bool,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            project: None,
            zone: None,
            image_family: "debian-12".to_string(),
            image_project: "debian-cloud".to_string(),
            owner: None,
            service_account: None,
            network: None,
            subnet: None,
            iap: false,
        }
    }
}

/// One kind of VM and how many of it may exist at once. The user defines pools; `res vm create`
/// can only pick one, never change its shape.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PoolConfig {
    /// Most VMs of this pool that may exist at once (running or stopped).
    pub max: u32,
    pub machine_type: String,
    #[serde(default = "default_disk_gb")]
    pub disk_gb: u32,
    /// Spot VMs are cheaper and preemptible.
    #[serde(default = "default_true")]
    pub spot: bool,
    /// Longest lifetime `res vm create --ttl` accepts for this pool, such as `12h`.
    #[serde(default = "default_max_ttl")]
    pub max_ttl: String,
    /// GPUs to attach, as `TYPE:COUNT` (`nvidia-tesla-t4:1`). GPUs cost real money: a pool that
    /// has one is the user's permission for it.
    pub gpu: Option<String>,
}

fn default_disk_gb() -> u32 {
    50
}

fn default_true() -> bool {
    true
}

fn default_max_ttl() -> String {
    "12h".to_string()
}

impl Config {
    /// The pool named `name`, or the only pool when none is named.
    pub fn pool(&self, name: Option<&str>, config_path: &Path) -> Result<(&str, &PoolConfig)> {
        let known = || self.pool.keys().cloned().collect::<Vec<_>>().join(", ");
        match name {
            Some(name) => self
                .pool
                .get_key_value(name)
                .map(|(k, v)| (k.as_str(), v))
                .with_context(|| format!("no pool '{name}' in {} (pools: {})", config_path.display(), known())),
            None => {
                let mut pools = self.pool.iter();
                match (pools.next(), pools.next()) {
                    (Some((k, v)), None) => Ok((k.as_str(), v)),
                    (None, _) => bail!("no pools defined; add a [pool.<name>] table to {}", config_path.display()),
                    _ => bail!("several pools defined; pick one with --pool ({})", known()),
                }
            }
        }
    }

    fn validate(&self) -> Result<()> {
        for name in self.pool.keys() {
            let ok = name.len() <= 40
                && name.starts_with(|c: char| c.is_ascii_lowercase())
                && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            if !ok {
                bail!("pool name '{name}' must be lowercase letters, digits and '-', starting with a letter");
            }
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?;
        let config: Self = toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        config.validate().with_context(|| format!("in {}", path.display()))?;
        Ok(config)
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
