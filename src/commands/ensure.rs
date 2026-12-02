use std::time::{Duration, Instant};

use anyhow::{Result, bail};

use crate::cli::EnsureArgs;
use crate::commands::Ctx;
use crate::exec::{Cmd, stderr_text};
use crate::probe::{probe, tcp_check, vm_describe};
use crate::spec::{Kind, Resource};
use crate::transfer::vm_ssh_cmd;

pub fn run(ctx: &Ctx, args: EnsureArgs) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    match resource.kind {
        Kind::Host => ensure_host(ctx, resource, args.timeout.unwrap_or(5)),
        Kind::Bucket => {
            let state = probe(ctx, resource);
            if !state.usable() {
                bail!("{} is {}: {}", resource.name, state.state, state.detail);
            }
            println!("{}", resource.bucket_uri());
            Ok(())
        }
        Kind::Vm => ensure_vm(resource, args.timeout.unwrap_or(180)),
    }
}

/// A host cannot be woken from here: wait briefly for it, then say it is not there.
fn ensure_host(ctx: &Ctx, resource: &Resource, timeout: u64) -> Result<()> {
    if ctx.self_name.as_deref() == Some(resource.name.as_str()) {
        println!("local");
        return Ok(());
    }
    let address = resource.address.as_deref().unwrap_or_default();
    let port = resource.port.unwrap_or(22);
    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        match tcp_check(address, port, Duration::from_secs(3)) {
            Ok(()) => {
                println!("{}", resource.ssh_target());
                return Ok(());
            }
            Err(why) if Instant::now() >= deadline => bail!(
                "{} is unreachable: {why}. It may be asleep or offline; a person has to wake it",
                resource.name
            ),
            Err(_) => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// Starts a stopped VM and waits until ssh works. Prints the address to reach it.
fn ensure_vm(resource: &Resource, timeout: u64) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut started = false;
    let mut last = String::from("not running yet");
    loop {
        let Some(info) = vm_describe(resource)? else {
            bail!("{}: instance not found (deleted at its ttl? `res vm prune` unregisters it)", resource.name);
        };
        match info.status.as_str() {
            "RUNNING" => match vm_ssh_cmd(resource, "true").output_timeout(Duration::from_secs(60)) {
                Ok(out) if out.status.success() => {
                    println!("{}", info.ip.unwrap_or_else(|| resource.locator()));
                    return Ok(());
                }
                Ok(out) => last = stderr_text(&out),
                Err(e) => last = format!("{e:#}"),
            },
            "TERMINATED" | "STOPPED" | "SUSPENDED" if !started => {
                eprintln!("starting {}", resource.name);
                let out = Cmd::new("gcloud")
                    .args([
                        "compute", "instances", "start",
                        resource.instance.as_deref().unwrap_or_default(),
                        "--project", resource.project.as_deref().unwrap_or_default(),
                        "--zone", resource.zone.as_deref().unwrap_or_default(),
                    ])
                    .output()?;
                if !out.status.success() {
                    bail!("could not start {}: {}", resource.name, stderr_text(&out));
                }
                started = true;
            }
            other => last = other.to_string(),
        }
        if Instant::now() >= deadline {
            bail!("{} not ready after {timeout}s (last: {last})", resource.name);
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}
