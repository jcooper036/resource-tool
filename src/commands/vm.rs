use anyhow::{Context, Result, bail};
use comfy_table::{Table, presets};
use serde_json::Value;

use crate::cli::{JsonArgs, VmCreateArgs, VmRmArgs};
use crate::commands::{Ctx, print_json};
use crate::config::{PoolConfig, parse_duration};
use crate::exec::{Cmd, stderr_text, stdout_text};
use crate::probe::vm_describe;
use crate::spec::{self, Kind, Resource};

const PREFIX: &str = "res-";

fn require<'a>(value: &'a Option<String>, key: &str, ctx: &Ctx) -> Result<&'a str> {
    value.as_deref().with_context(|| {
        format!("set vm.{key} in {} first", ctx.home.config_path().display())
    })
}

fn label_value(raw: &str) -> String {
    raw.to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect()
}

fn valid_vm_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 50
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.ends_with('-')
}

/// Every VM res created in the project, whichever machine created it. Self-deleted and preempted
/// VMs are gone from this list, so they stop counting against their pool.
fn created_instances(project: &str) -> Result<Vec<Value>> {
    let out = Cmd::new("gcloud")
        .args(["compute", "instances", "list", "--project", project])
        .args(["--filter=labels.created-by=res", "--format=json"])
        .output()?;
    if !out.status.success() {
        bail!("vm list failed: {}", stderr_text(&out));
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn in_pool(instances: &[Value], pool: &str) -> usize {
    instances.iter().filter(|vm| vm["labels"]["res-pool"].as_str() == Some(pool)).count()
}

/// The create command, with every guardrail applied. Pure so it can be inspected with `--dry-run`.
fn create_cmd(
    ctx: &Ctx,
    args: &VmCreateArgs,
    pool_name: &str,
    pool: &PoolConfig,
    project: &str,
    zone: &str,
) -> Result<Cmd> {
    let vm = &ctx.config.vm;
    let ttl = parse_duration(&args.ttl)?;
    let max = parse_duration(&pool.max_ttl)?;
    if ttl == 0 || ttl > max {
        bail!("--ttl {} is outside 1s..{} (max_ttl of pool '{pool_name}')", args.ttl, pool.max_ttl);
    }
    let instance = format!("{PREFIX}{}", args.name);
    let mut labels = vec![
        "created-by=res".to_string(),
        format!("res-name={}", args.name),
        format!("res-pool={pool_name}"),
        format!("ttl={}", label_value(&args.ttl)),
    ];
    if let Some(owner) = &vm.owner {
        labels.push(format!("owner={}", label_value(owner)));
    }
    let mut cmd = Cmd::new("gcloud").args([
        "compute".to_string(),
        "instances".to_string(),
        "create".to_string(),
        instance,
        "--project".to_string(),
        project.to_string(),
        "--zone".to_string(),
        zone.to_string(),
        format!("--machine-type={}", pool.machine_type),
        format!("--image-family={}", vm.image_family),
        format!("--image-project={}", vm.image_project),
        format!("--boot-disk-size={}GB", pool.disk_gb),
        format!("--labels={}", labels.join(",")),
        // The VM deletes itself even if nobody remembers it.
        format!("--max-run-duration={ttl}s"),
        "--instance-termination-action=DELETE".to_string(),
        // Keep the shared project-wide ssh keys off this VM. gcloud then puts the caller's key in
        // this instance's own metadata, which disappears with the VM, instead of in the project's.
        "--metadata=block-project-ssh-keys=TRUE".to_string(),
        "--format=json".to_string(),
    ]);
    if pool.spot {
        cmd = cmd.arg("--provisioning-model=SPOT");
    }
    if let Some(account) = &vm.service_account {
        cmd = cmd.args([format!("--service-account={account}"), "--scopes=cloud-platform".to_string()]);
    }
    if let Some(network) = &vm.network {
        cmd = cmd.arg(format!("--network={network}"));
    }
    if let Some(subnet) = &vm.subnet {
        cmd = cmd.arg(format!("--subnet={subnet}"));
    }
    if vm.iap {
        cmd = cmd.arg("--no-address");
    }
    if let Some(gpu) = &pool.gpu {
        let (kind, count) = gpu
            .split_once(':')
            .filter(|(k, c)| !k.is_empty() && c.parse::<u32>().is_ok_and(|n| n > 0))
            .with_context(|| format!("gpu of pool '{pool_name}' must look like nvidia-tesla-t4:1"))?;
        cmd = cmd.args([
            format!("--accelerator=type={kind},count={count}"),
            "--maintenance-policy=TERMINATE".to_string(),
        ]);
    }
    Ok(cmd)
}

pub fn create(ctx: &Ctx, args: VmCreateArgs) -> Result<()> {
    let project = require(&ctx.config.vm.project, "project", ctx)?;
    let zone = require(&ctx.config.vm.zone, "zone", ctx)?;
    let (pool_name, pool) = ctx.config.pool(args.pool.as_deref(), &ctx.home.config_path())?;
    if !valid_vm_name(&args.name) {
        bail!("vm name '{}' must be lowercase letters, digits and '-', starting with a letter", args.name);
    }
    if ctx.resources.iter().any(|r| r.name == args.name) {
        bail!("a resource named '{}' already exists", args.name);
    }
    let cmd = create_cmd(ctx, &args, pool_name, pool, project, zone)?;
    if args.dry_run {
        println!("{}", cmd.display());
        return Ok(());
    }
    let used = in_pool(&created_instances(project)?, pool_name);
    if used >= pool.max as usize {
        bail!(
            "pool '{pool_name}' is full ({used}/{}); free a slot with `res vm rm <name>` or wait for one to expire (`res vm ls`)",
            pool.max
        );
    }
    let ttl = parse_duration(&args.ttl)?;
    let out = cmd.output()?;
    if !out.status.success() {
        bail!("vm create failed: {}", stderr_text(&out));
    }
    let expires = chrono::Local::now() + chrono::Duration::seconds(i64::try_from(ttl)?);
    let resource = Resource {
        name: args.name.clone(),
        kind: Kind::Vm,
        instance: Some(format!("{PREFIX}{}", args.name)),
        project: Some(project.to_string()),
        zone: Some(zone.to_string()),
        iap: ctx.config.vm.iap,
        ephemeral: true,
        expires_at: Some(expires.to_rfc3339()),
        gpu: pool.gpu.clone(),
        description: Some(format!(
            "{} {} (pool {pool_name})",
            pool.machine_type,
            if pool.spot { "spot" } else { "standard" }
        )),
        ..Default::default()
    };
    spec::save_new(&ctx.home.resources_dir(), &resource)?;
    eprintln!("created {}; it deletes itself at {}. Use `res ensure {}` to wait for ssh", resource.instance.as_deref().unwrap_or_default(), expires.to_rfc3339(), args.name);
    println!("{}", args.name);
    Ok(())
}

pub fn ls(ctx: &Ctx, args: JsonArgs) -> Result<()> {
    let project = require(&ctx.config.vm.project, "project", ctx)?;
    let instances = created_instances(project)?;
    if args.json {
        return print_json(&instances);
    }
    if instances.is_empty() {
        eprintln!("no res-created VMs in {project}");
    } else {
        let mut table = Table::new();
        table.load_style(presets::NOTHING);
        table.set_header(["NAME", "INSTANCE", "POOL", "STATE", "TYPE", "TTL", "OWNER", "REGISTERED"]);
        for vm in &instances {
            let instance = vm["name"].as_str().unwrap_or_default();
            let last = |url: &Value| url.as_str().and_then(|u| u.rsplit('/').next()).unwrap_or_default().to_string();
            let registered = ctx.resources.iter().any(|r| r.instance.as_deref() == Some(instance));
            table.add_row([
                vm["labels"]["res-name"].as_str().unwrap_or_default().to_string(),
                instance.to_string(),
                vm["labels"]["res-pool"].as_str().unwrap_or_default().to_string(),
                vm["status"].as_str().unwrap_or_default().to_string(),
                last(&vm["machineType"]),
                vm["labels"]["ttl"].as_str().unwrap_or_default().to_string(),
                vm["labels"]["owner"].as_str().unwrap_or_default().to_string(),
                if registered { "yes" } else { "no (created elsewhere)" }.to_string(),
            ]);
        }
        println!("{table}");
    }
    for (name, pool) in &ctx.config.pool {
        eprintln!("pool {name}: {}/{} in use", in_pool(&instances, name), pool.max);
    }
    Ok(())
}

pub fn rm(ctx: &Ctx, args: VmRmArgs) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    if resource.kind != Kind::Vm {
        bail!("'{}' is not a vm", args.name);
    }
    let delete = Cmd::new("gcloud").args([
        "compute".to_string(),
        "instances".to_string(),
        "delete".to_string(),
        resource.instance.clone().unwrap_or_default(),
        "--project".to_string(),
        resource.project.clone().unwrap_or_default(),
        "--zone".to_string(),
        resource.zone.clone().unwrap_or_default(),
        "--quiet".to_string(),
    ]);
    if args.dry_run {
        println!("{}", delete.display());
        return Ok(());
    }
    match vm_describe(resource)? {
        None => eprintln!("{} is already gone; unregistering", resource.name),
        Some(info) => {
            // Only delete what res created. A VM someone registered by hand is not ours to remove.
            if info.labels.get("created-by").map(String::as_str) != Some("res") {
                bail!("'{}' was not created by res (no created-by=res label); delete it yourself", resource.name);
            }
            let out = delete.output()?;
            if !out.status.success() {
                bail!("vm delete failed: {}", stderr_text(&out));
            }
            let note = stdout_text(&out);
            if !note.is_empty() {
                eprintln!("{note}");
            }
        }
    }
    spec::remove(&ctx.home.resources_dir(), &resource.name)?;
    println!("deleted {}", resource.name);
    Ok(())
}

/// Auto-deleted VMs leave their registry entry behind; this removes the entries.
pub fn prune(ctx: &Ctx) -> Result<()> {
    let mut removed = 0;
    for resource in ctx.resources.iter().filter(|r| r.kind == Kind::Vm && r.ephemeral) {
        if vm_describe(resource)?.is_none() {
            spec::remove(&ctx.home.resources_dir(), &resource.name)?;
            println!("unregistered {}", resource.name);
            removed += 1;
        }
    }
    if removed == 0 {
        eprintln!("nothing to prune");
    }
    Ok(())
}
