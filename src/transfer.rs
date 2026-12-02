use std::fs::File;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

use crate::endpoint::{Endpoint, Side};
use crate::exec::{Cmd, sh_quote, stderr_text, stdout_text};
use crate::probe::tcp_check;
use crate::spec::Resource;

pub struct Opts {
    pub recursive: bool,
    pub force: bool,
    pub dry_run: bool,
}

/// `ssh` against a registered host, running `script` through the remote shell.
pub fn ssh_cmd(resource: &Resource, script: &str) -> Cmd {
    let mut cmd = Cmd::new("ssh").args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=8"]);
    if let Some(port) = resource.port {
        cmd = cmd.args(["-p".to_string(), port.to_string()]);
    }
    cmd.arg(resource.ssh_target()).arg("--").arg(script)
}

/// `gcloud compute ssh` against a registered VM.
pub fn vm_ssh_cmd(resource: &Resource, script: &str) -> Cmd {
    let mut cmd = gcloud_vm(Cmd::new("gcloud").args(["compute", "ssh"]), resource).arg("--quiet");
    if resource.iap {
        cmd = cmd.arg("--tunnel-through-iap");
    }
    cmd.arg("--command").arg(script)
}

fn gcloud_vm(cmd: Cmd, resource: &Resource) -> Cmd {
    cmd.args([
        resource.instance.clone().unwrap_or_default(),
        "--project".to_string(),
        resource.project.clone().unwrap_or_default(),
        "--zone".to_string(),
        resource.zone.clone().unwrap_or_default(),
    ])
}

/// A command that runs `script` on the endpoint's remote side. `None` for local and bucket sides.
pub fn remote_script(side: &Side, script: &str) -> Option<Cmd> {
    match side {
        Side::Ssh(r) => Some(ssh_cmd(r, script)),
        Side::Vm(r) => Some(vm_ssh_cmd(r, script)),
        Side::Local | Side::Gs => None,
    }
}

/// Quotes a path for the remote shell but keeps a leading `~/` live, so it still expands to the remote home.
fn remote_quote(path: &str) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("~/{}", sh_quote(rest)),
        None => sh_quote(path),
    }
}

fn basename(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn remote_arg(endpoint: &Endpoint, path: &str) -> String {
    match &endpoint.side {
        Side::Ssh(r) => format!("{}:{path}", r.ssh_target()),
        Side::Vm(r) => format!("{}:{path}", r.instance.as_deref().unwrap_or_default()),
        Side::Local | Side::Gs => path.to_string(),
    }
}

/// One tool invocation moving data between two endpoints, at least one of which is local, or both buckets.
fn leg(src: &Endpoint, src_path: &str, dst: &Endpoint, dst_path: &str, recursive: bool) -> Cmd {
    let from = remote_arg(src, src_path);
    let to = remote_arg(dst, dst_path);
    match (&src.side, &dst.side) {
        (Side::Ssh(r), _) | (_, Side::Ssh(r)) => {
            let mut cmd = Cmd::new("scp").args(["-q", "-p", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8"]);
            if let Some(port) = r.port {
                cmd = cmd.args(["-P".to_string(), port.to_string()]);
            }
            if recursive {
                cmd = cmd.arg("-r");
            }
            cmd.arg(from).arg(to)
        }
        (Side::Vm(r), _) | (_, Side::Vm(r)) => {
            let mut cmd = gcloud_vm_scp(r);
            if recursive {
                cmd = cmd.arg("--recurse");
            }
            cmd.arg(from).arg(to)
        }
        _ => {
            let mut cmd = Cmd::new("gcloud").args(["storage", "cp"]);
            if recursive {
                cmd = cmd.arg("--recursive");
            }
            cmd.arg(from).arg(to)
        }
    }
}

fn gcloud_vm_scp(resource: &Resource) -> Cmd {
    let mut cmd = Cmd::new("gcloud").args([
        "compute".to_string(),
        "scp".to_string(),
        "--project".to_string(),
        resource.project.clone().unwrap_or_default(),
        "--zone".to_string(),
        resource.zone.clone().unwrap_or_default(),
        "--quiet".to_string(),
    ]);
    if resource.iap {
        cmd = cmd.arg("--tunnel-through-iap");
    }
    cmd
}

fn exists(endpoint: &Endpoint) -> Result<bool> {
    match &endpoint.side {
        Side::Local => Ok(Path::new(&endpoint.path).exists()),
        Side::Ssh(_) | Side::Vm(_) => {
            let script = format!("test -e {}", remote_quote(&endpoint.path));
            let out = remote_script(&endpoint.side, &script)
                .context("no remote side")?
                .output()?;
            match out.status.code() {
                Some(0) => Ok(true),
                Some(1) => Ok(false),
                _ => bail!("could not check {}: {}", endpoint.display(), stderr_text(&out)),
            }
        }
        Side::Gs => {
            let out = Cmd::new("gcloud")
                .args(["storage", "ls"])
                .arg(&endpoint.path)
                .output()?;
            if out.status.success() {
                return Ok(true);
            }
            let why = stderr_text(&out);
            if why.contains("matched no objects") {
                Ok(false)
            } else {
                bail!("could not check {}: {why}", endpoint.display())
            }
        }
    }
}

fn sha256_file(path: &str) -> Result<String> {
    let mut file = File::open(path).with_context(|| format!("opening {path}"))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// sha256 of a file, where the side can compute one. Buckets cannot; gcloud validates its own transfers.
fn digest(endpoint: &Endpoint) -> Result<Option<String>> {
    match &endpoint.side {
        Side::Local if Path::new(&endpoint.path).is_file() => Ok(Some(sha256_file(&endpoint.path)?)),
        Side::Local | Side::Gs => Ok(None),
        Side::Ssh(_) | Side::Vm(_) => {
            let path = remote_quote(&endpoint.path);
            let script = format!("sha256sum -- {path} 2>/dev/null || shasum -a 256 -- {path}");
            let out = remote_script(&endpoint.side, &script)
                .context("no remote side")?
                .output()?;
            if !out.status.success() {
                bail!("could not hash {}: {}", endpoint.display(), stderr_text(&out));
            }
            Ok(stdout_text(&out)
                .split_whitespace()
                .next()
                .filter(|h| h.len() == 64)
                .map(str::to_string))
        }
    }
}

/// Fails fast, with advice, when a registered host does not answer on its ssh port.
pub fn require_reachable(resource: &Resource) -> Result<()> {
    let address = resource.address.as_deref().unwrap_or_default();
    let port = resource.port.unwrap_or(22);
    if let Err(why) = tcp_check(address, port, Duration::from_secs(3)) {
        bail!(
            "{} is unreachable ({why}). It may be asleep or offline. Put the file in a shared bucket with `res put` and fetch it when the host is back",
            resource.name
        );
    }
    Ok(())
}

fn preflight(endpoint: &Endpoint) -> Result<()> {
    match &endpoint.side {
        Side::Ssh(resource) => require_reachable(resource),
        _ => Ok(()),
    }
}

fn run_leg(cmd: &Cmd, dry_run: bool) -> Result<()> {
    if dry_run {
        println!("{}", cmd.display());
        return Ok(());
    }
    cmd.run()
}

/// Copies `src` to `dst` and returns where the data ended up. `dst` ending in `/`, an existing local
/// directory, or any `--recursive` copy means "into this directory". Refuses to overwrite without `--force`.
pub fn copy(src: &Endpoint, dst: &Endpoint, opts: &Opts) -> Result<Endpoint> {
    if matches!(src.side, Side::Local) && matches!(dst.side, Side::Local) {
        bail!("both ends are on this machine; use cp");
    }
    // `host:` alone means the login directory.
    let dst_home;
    let dst = if matches!(dst.side, Side::Ssh(_) | Side::Vm(_)) && dst.path.is_empty() {
        dst_home = dst.with_path("./".to_string());
        &dst_home
    } else {
        dst
    };
    let base = basename(&src.path);
    if base.is_empty() {
        bail!("cannot copy '{}': no file name", src.path);
    }
    let into_dir = opts.recursive
        || dst.is_dir_hint()
        || (matches!(dst.side, Side::Local) && Path::new(&dst.path).is_dir());
    let final_dst = if into_dir { dst.join(&base) } else { dst.clone() };
    // A directory copy is handed the parent; the tools create `<parent>/<name>` themselves.
    let dst_target = if opts.recursive {
        format!("{}/", dst.path.trim_end_matches('/'))
    } else {
        final_dst.path.clone()
    };

    if !opts.dry_run {
        preflight(src)?;
        preflight(dst)?;
        if matches!(dst.side, Side::Local) && opts.recursive {
            // gcloud and cp want the parent directory to exist for a directory copy.
            std::fs::create_dir_all(&dst.path).with_context(|| format!("creating {}", dst.path))?;
        }
        if !opts.force && exists(&final_dst)? {
            bail!("{} already exists; pass --force to overwrite", final_dst.display());
        }
    }

    // Copying into a folder that does not exist yet creates it, as `mkdir -p` would.
    if into_dir && let Some(mkdir) = remote_script(&dst.side, &format!("mkdir -p {}", remote_quote(&dst.path))) {
        if opts.dry_run {
            println!("{}", mkdir.display());
        } else {
            let out = mkdir.output()?;
            if !out.status.success() {
                bail!("could not create {}: {}", dst.display(), stderr_text(&out));
            }
        }
    }

    let direct = matches!(
        (&src.side, &dst.side),
        (Side::Local, _) | (_, Side::Local) | (Side::Gs, Side::Gs)
    );
    if direct {
        run_leg(&leg(src, &src.path, dst, &dst_target, opts.recursive), opts.dry_run)?;
    } else {
        // Neither end is this machine and no tool links them: go through a local staging directory.
        let staging = if opts.dry_run {
            None
        } else {
            Some(tempfile::tempdir().context("creating staging directory")?)
        };
        let stage_dir = staging
            .as_ref()
            .map_or("/tmp/res-staging".to_string(), |dir| dir.path().to_string_lossy().into_owned());
        let staged = Endpoint::local(format!("{stage_dir}/{base}"));
        let stage_target = if opts.recursive { format!("{stage_dir}/") } else { staged.path.clone() };
        run_leg(&leg(src, &src.path, &staged, &stage_target, opts.recursive), opts.dry_run)?;
        run_leg(&leg(&staged, &staged.path, dst, &dst_target, opts.recursive), opts.dry_run)?;
    }

    if !opts.recursive && !opts.dry_run {
        match (digest(src)?, digest(&final_dst)?) {
            (Some(a), Some(b)) if a == b => eprintln!("verified sha256 {}", &a[..16]),
            (Some(_), Some(_)) => bail!("checksum mismatch after copying to {}", final_dst.display()),
            _ => eprintln!("not hash-verified here (a bucket side; gcloud validates its own transfers)"),
        }
    }
    Ok(final_dst)
}
