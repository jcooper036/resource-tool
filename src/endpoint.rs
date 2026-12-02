use anyhow::{Result, bail};

use crate::commands::Ctx;
use crate::spec::{Kind, Resource, validate_name};

/// Where one end of a copy lives.
#[derive(Debug, Clone)]
pub enum Side {
    /// A path on this machine (including a path on the registered host that is this machine).
    Local,
    /// A registered host that is not this machine, reached with ssh/scp.
    Ssh(Resource),
    /// A registered VM, reached with gcloud.
    Vm(Resource),
    /// A `gs://` location.
    Gs,
}

#[derive(Debug, Clone)]
pub struct Endpoint {
    pub side: Side,
    /// A local or remote path, or the full `gs://` URL.
    pub path: String,
}

impl Endpoint {
    pub fn local(path: impl Into<String>) -> Self {
        Self {
            side: Side::Local,
            path: path.into(),
        }
    }

    pub fn gs(url: impl Into<String>) -> Self {
        Self {
            side: Side::Gs,
            path: url.into(),
        }
    }

    /// `NAME:path`, a plain path, or a `gs://` URL: what a person would type.
    pub fn display(&self) -> String {
        match &self.side {
            Side::Local | Side::Gs => self.path.clone(),
            Side::Ssh(r) | Side::Vm(r) => format!("{}:{}", r.name, self.path),
        }
    }

    pub fn is_dir_hint(&self) -> bool {
        self.path.ends_with('/')
    }

    pub fn with_path(&self, path: String) -> Self {
        Self {
            side: self.side.clone(),
            path,
        }
    }

    /// `<dir>/<name>`, whatever the dir's trailing slash.
    pub fn join(&self, name: &str) -> Self {
        self.with_path(format!("{}/{}", self.path.trim_end_matches('/'), name))
    }

    pub fn side_label(&self) -> &'static str {
        match self.side {
            Side::Local => "this machine",
            Side::Ssh(_) => "a peer host",
            Side::Vm(_) => "a vm",
            Side::Gs => "a bucket",
        }
    }

    /// Parses `NAME:path` (a registered resource), `gs://...`, or a plain local path.
    /// A local path that contains a colon must start with `./` or `/`.
    pub fn parse(raw: &str, ctx: &Ctx) -> Result<Self> {
        if raw.starts_with("gs://") {
            return Ok(Self::gs(raw));
        }
        let Some((head, rest)) = raw.split_once(':') else {
            return Ok(Self::local(expand_home(raw)));
        };
        if raw.starts_with('.') || raw.starts_with('/') || validate_name(head).is_err() {
            return Ok(Self::local(expand_home(raw)));
        }
        let Some(resource) = ctx.resources.iter().find(|r| r.name == head) else {
            bail!(
                "'{head}' is not a registered resource (see `res registry`); prefix a local path containing ':' with ./"
            );
        };
        Ok(match resource.kind {
            Kind::Host if ctx.self_name.as_deref() == Some(head) => {
                Self::local(expand_home(rest))
            }
            Kind::Host => Self {
                side: Side::Ssh(resource.clone()),
                path: rest.to_string(),
            },
            Kind::Bucket => Self::gs(format!(
                "{}/{}",
                resource.bucket_uri(),
                rest.trim_start_matches('/')
            )),
            Kind::Vm => Self {
                side: Side::Vm(resource.clone()),
                path: rest.to_string(),
            },
        })
    }
}

fn expand_home(path: &str) -> String {
    if path == "~" {
        return home_dir();
    }
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", home_dir().trim_end_matches('/')),
        None => path.to_string(),
    }
}

fn home_dir() -> String {
    dirs::home_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "~".to_string())
}
