use anyhow::{Result, bail};

use crate::cli::{AddArgs, NameArg};
use crate::commands::Ctx;
use crate::spec::{self, Kind, Resource};

pub fn add(ctx: &Ctx, args: AddArgs) -> Result<()> {
    let misplaced: Vec<&str> = [
        ("--address", args.address.is_some(), Kind::Host),
        ("--user", args.user.is_some(), Kind::Host),
        ("--port", args.port.is_some(), Kind::Host),
        ("--hostname", !args.hostnames.is_empty(), Kind::Host),
        ("--uri", args.uri.is_some(), Kind::Bucket),
        ("--default", args.default, Kind::Bucket),
        ("--instance", args.instance.is_some(), Kind::Vm),
        ("--project", args.project.is_some(), Kind::Vm),
        ("--zone", args.zone.is_some(), Kind::Vm),
        ("--iap", args.iap, Kind::Vm),
    ]
    .into_iter()
    .filter(|(_, set, kind)| *set && *kind != args.kind)
    .map(|(flag, _, _)| flag)
    .collect();
    if !misplaced.is_empty() {
        bail!("{} do not apply to a {}", misplaced.join(", "), args.kind.label());
    }
    let resource = Resource {
        name: args.name,
        kind: args.kind,
        description: args.description,
        hostnames: args.hostnames,
        address: args.address,
        user: args.user,
        port: args.port,
        uri: args.uri,
        default: args.default,
        instance: args.instance,
        project: args.project,
        zone: args.zone,
        iap: args.iap,
        cpus: args.cpus,
        memory_gb: args.memory_gb,
        disk_gb: args.disk_gb,
        gpu: args.gpu,
        ..Default::default()
    };
    let path = spec::save_new(&ctx.home.resources_dir(), &resource)?;
    println!("created {}", path.display());
    Ok(())
}

pub fn remove(ctx: &Ctx, args: NameArg) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    if resource.ephemeral {
        bail!("'{}' was created by `res vm create`; delete it with `res vm rm {}`", args.name, args.name);
    }
    spec::remove(&ctx.home.resources_dir(), &args.name)?;
    println!("removed {} (the resource itself is untouched)", args.name);
    Ok(())
}
