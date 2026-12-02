use anyhow::{Result, bail};

use crate::cli::RunArgs;
use crate::commands::{Ctx, Exit};
use crate::exec::{Cmd, sh_quote};
use crate::spec::Kind;
use crate::transfer::{require_reachable, ssh_cmd, vm_ssh_cmd};

/// Runs a command where the resource is and passes its exit status through.
pub fn run(ctx: &Ctx, args: RunArgs) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    let is_self = ctx.self_name.as_deref() == Some(resource.name.as_str());
    let script = args
        .command
        .iter()
        .map(|part| sh_quote(part))
        .collect::<Vec<_>>()
        .join(" ");
    let cmd = match resource.kind {
        Kind::Host if is_self => Cmd::new(&args.command[0]).args(args.command[1..].to_vec()),
        Kind::Host => ssh_cmd(resource, &script),
        Kind::Vm => vm_ssh_cmd(resource, &script),
        Kind::Bucket => bail!("'{}' is a bucket; nothing runs there", resource.name),
    };
    if args.dry_run {
        println!("{}", cmd.display());
        return Ok(());
    }
    if resource.kind == Kind::Host && !is_self {
        require_reachable(resource)?;
    }
    match cmd.run_code()? {
        0 => Ok(()),
        code => Err(Exit(code).into()),
    }
}
