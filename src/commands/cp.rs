use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::cli::{CpArgs, PutArgs};
use crate::commands::Ctx;
use crate::endpoint::Endpoint;
use crate::exec::{Cmd, stdout_text};
use crate::spec::{Kind, Resource};
use crate::transfer::{Opts, copy};

pub fn cp(ctx: &Ctx, args: CpArgs) -> Result<()> {
    let src = Endpoint::parse(&args.src, ctx)?;
    let dst = Endpoint::parse(&args.dst, ctx)?;
    let opts = Opts {
        recursive: args.recursive,
        force: args.force,
        dry_run: args.dry_run,
    };
    let landed = copy(&src, &dst, &opts)?;
    if !args.dry_run {
        println!("{}", landed.display());
    }
    Ok(())
}

fn pick_bucket<'a>(ctx: &'a Ctx, name: Option<&str>) -> Result<&'a Resource> {
    if let Some(name) = name {
        let resource = ctx.find(name)?;
        if resource.kind != Kind::Bucket {
            bail!("'{name}' is not a bucket");
        }
        return Ok(resource);
    }
    let buckets: Vec<&Resource> = ctx.resources.iter().filter(|r| r.kind == Kind::Bucket).collect();
    match buckets.as_slice() {
        [] => bail!("no bucket registered; `res add <name> --kind bucket --uri gs://<bucket> --default`"),
        [only] => Ok(only),
        many => many
            .iter()
            .find(|r| r.default)
            .copied()
            .context("several buckets and none marked default; pass --bucket"),
    }
}

/// The repo the current directory belongs to (the main checkout for a worktree), else the directory itself.
fn default_project() -> String {
    let from_git = Cmd::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| stdout_text(&out))
        .and_then(|dir| {
            let dir = Path::new(&dir);
            (dir.file_name().is_some_and(|n| n == ".git"))
                .then(|| dir.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()))
                .flatten()
        });
    let name = from_git.unwrap_or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "misc".to_string())
    });
    name.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '-' })
        .collect()
}

/// Uploads each file to `<bucket>/<project>/<date>/` and prints the resulting URLs.
pub fn put(ctx: &Ctx, args: PutArgs) -> Result<()> {
    let bucket = pick_bucket(ctx, args.bucket.as_deref())?;
    let folder = match (&args.path, &args.project) {
        (Some(path), _) => path.trim_matches('/').to_string(),
        (None, project) => format!(
            "{}/{}",
            project.clone().unwrap_or_else(default_project),
            chrono::Local::now().format("%Y-%m-%d")
        ),
    };
    let dst = Endpoint::gs(format!("{}/{}/", bucket.bucket_uri(), folder));
    for file in &args.files {
        if !file.exists() {
            bail!("{} does not exist", file.display());
        }
        let opts = Opts {
            recursive: file.is_dir(),
            force: false,
            dry_run: args.dry_run,
        };
        let src = Endpoint::local(file.to_string_lossy().into_owned());
        let landed = copy(&src, &dst, &opts)?;
        if !args.dry_run {
            println!("{}", landed.display());
        }
    }
    Ok(())
}
