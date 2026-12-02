use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A machine reached over ssh (a laptop, a desktop, a server).
    #[default]
    Host,
    /// An object store location, `gs://...`.
    Bucket,
    /// A cloud VM reached through `gcloud compute`.
    Vm,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Host => "host",
            Kind::Bucket => "bucket",
            Kind::Vm => "vm",
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One registered resource. Stored as `<name>.toml`; which fields apply depends on `kind`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Resource {
    pub name: String,
    pub kind: Kind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,

    /// host: names this machine reports for itself (`scutil --get LocalHostName`, `hostname`).
    /// `res whoami` matches the local machine against them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hostnames: Vec<String>,
    /// host: what ssh connects to (a tailnet name, a DNS name, an IP).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,

    /// bucket: `gs://name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    /// bucket: where `res put` uploads when no bucket is named.
    #[serde(skip_serializing_if = "is_false")]
    pub default: bool,

    /// vm: the instance and where it lives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    /// vm: reach it through Identity-Aware Proxy instead of a public address.
    #[serde(skip_serializing_if = "is_false")]
    pub iap: bool,
    /// vm: created by `res vm create`; `res vm rm` may delete it.
    #[serde(skip_serializing_if = "is_false")]
    pub ephemeral: bool,
    /// vm: RFC 3339 time the VM deletes itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,

    /// What the resource can do, so work can be placed on it. All optional.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cpus: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_gb: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disk_gb: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu: Option<String>,
}

impl Resource {
    pub fn validate(&self) -> Result<()> {
        validate_name(&self.name)?;
        match self.kind {
            Kind::Host => {
                let address = self.address.as_deref().unwrap_or_default();
                if address.is_empty() || address.starts_with('-') || address.contains(char::is_whitespace) {
                    bail!("host '{}' needs an address (no spaces, not starting with '-')", self.name);
                }
                if let Some(user) = &self.user
                    && (user.is_empty() || user.starts_with('-') || user.contains(char::is_whitespace))
                {
                    bail!("host '{}' has an invalid user", self.name);
                }
            }
            Kind::Bucket => {
                let uri = self.uri.as_deref().unwrap_or_default();
                let rest = uri.strip_prefix("gs://").unwrap_or_default();
                if rest.is_empty() || rest.contains('/') || rest.contains(char::is_whitespace) {
                    bail!("bucket '{}' needs a uri of the form gs://bucket-name (no path)", self.name);
                }
            }
            Kind::Vm => {
                for (field, value) in [
                    ("instance", &self.instance),
                    ("project", &self.project),
                    ("zone", &self.zone),
                ] {
                    let value = value.as_deref().unwrap_or_default();
                    if value.is_empty() || value.starts_with('-') || value.contains(char::is_whitespace) {
                        bail!("vm '{}' needs {field}", self.name);
                    }
                }
            }
        }
        Ok(())
    }

    /// `user@address` for ssh and scp.
    pub fn ssh_target(&self) -> String {
        let address = self.address.as_deref().unwrap_or_default();
        match &self.user {
            Some(user) => format!("{user}@{address}"),
            None => address.to_string(),
        }
    }

    pub fn bucket_uri(&self) -> &str {
        self.uri.as_deref().unwrap_or_default()
    }

    /// Where the resource is, in one cell: address, uri, or instance.
    pub fn locator(&self) -> String {
        match self.kind {
            Kind::Host => self.ssh_target(),
            Kind::Bucket => self.bucket_uri().to_string(),
            Kind::Vm => format!(
                "{}/{}/{}",
                self.project.as_deref().unwrap_or("?"),
                self.zone.as_deref().unwrap_or("?"),
                self.instance.as_deref().unwrap_or("?")
            ),
        }
    }

    pub fn capabilities(&self) -> String {
        let mut parts = Vec::new();
        if let Some(cpus) = self.cpus {
            parts.push(format!("{cpus} cpu"));
        }
        if let Some(memory) = self.memory_gb {
            parts.push(format!("{memory} GB ram"));
        }
        if let Some(disk) = self.disk_gb {
            parts.push(format!("{disk} GB disk"));
        }
        if let Some(gpu) = &self.gpu {
            parts.push(format!("gpu {gpu}"));
        }
        parts.join(", ")
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !valid {
        bail!("name '{name}' must be non-empty [A-Za-z0-9_-]");
    }
    Ok(())
}

pub fn spec_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.toml"))
}

pub fn load(path: &Path) -> Result<Resource> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let resource: Resource =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    resource
        .validate()
        .with_context(|| format!("validating {}", path.display()))?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if stem != resource.name {
        bail!("{}: name '{}' must match file name", path.display(), resource.name);
    }
    Ok(resource)
}

pub fn load_all(dir: &Path) -> Result<Vec<Resource>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    paths.iter().map(|p| load(p)).collect()
}

pub fn save_new(dir: &Path, resource: &Resource) -> Result<PathBuf> {
    resource.validate()?;
    let path = spec_path(dir, &resource.name);
    if path.exists() {
        bail!("resource '{}' already exists at {}", resource.name, path.display());
    }
    std::fs::write(&path, toml::to_string_pretty(resource)?)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

pub fn remove(dir: &Path, name: &str) -> Result<()> {
    let path = spec_path(dir, name);
    if !path.exists() {
        bail!("no resource '{name}' in {}", dir.display());
    }
    std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))
}
