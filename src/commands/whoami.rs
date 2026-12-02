use anyhow::{Result, bail};
use serde::Serialize;

use crate::cli::JsonArgs;
use crate::commands::{Ctx, print_json};
use crate::probe::local_hostnames;
use crate::spec::Resource;

#[derive(Serialize)]
struct Who<'a> {
    name: &'a str,
    hostnames_seen: Vec<String>,
    resource: &'a Resource,
}

pub fn run(ctx: &Ctx, args: JsonArgs) -> Result<()> {
    let seen = local_hostnames();
    let Some(name) = ctx.self_name.as_deref() else {
        bail!(
            "this machine (reports {}) matches no registered host. Add one of those names with `res add <name> --kind host --address <addr> --hostname <name>`",
            if seen.is_empty() { "no hostname".to_string() } else { seen.join(", ") }
        );
    };
    if args.json {
        return print_json(&Who {
            name,
            hostnames_seen: seen,
            resource: ctx.find(name)?,
        });
    }
    println!("{name}");
    Ok(())
}
