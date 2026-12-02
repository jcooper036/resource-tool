use std::path::PathBuf;

use anyhow::{Context, Result};

/// The state directory. Holds the registry and optional config; never part of the repo.
pub struct Home {
    pub root: PathBuf,
}

impl Home {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn resolve(override_root: Option<PathBuf>) -> Result<Self> {
        let root = match override_root {
            Some(root) => root,
            None => dirs::home_dir().context("no home directory")?.join(".res"),
        };
        Ok(Self::new(root))
    }

    pub fn resources_dir(&self) -> PathBuf {
        self.root.join("resources")
    }

    pub fn config_path(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn ensure(&self) -> Result<()> {
        let dir = self.resources_dir();
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))
    }
}
