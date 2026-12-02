use anyhow::Result;
use comfy_table::{Table, presets};
use serde::Serialize;

use crate::cli::{JsonArgs, NameArg, ShowArgs};
use crate::commands::{Ctx, Silent, print_json};
use crate::probe::{Disk, Probe, disk_usage, probe, vm_describe};
use crate::spec::{Kind, Resource};

#[derive(Serialize)]
struct Row<'a> {
    name: &'a str,
    kind: &'static str,
    state: &'static str,
    #[serde(rename = "where")]
    locator: String,
    detail: String,
}

pub fn status(ctx: &Ctx, args: JsonArgs) -> Result<()> {
    // Probes can take seconds each, so run them side by side.
    let probes: Vec<Probe> = std::thread::scope(|scope| {
        let handles: Vec<_> = ctx
            .resources
            .iter()
            .map(|resource| scope.spawn(move || probe(ctx, resource)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("probe thread panicked"))
            .collect()
    });
    let rows: Vec<Row> = ctx
        .resources
        .iter()
        .zip(probes)
        .map(|(resource, probe)| Row {
            name: &resource.name,
            kind: resource.kind.label(),
            state: probe.state,
            locator: resource.locator(),
            detail: probe.detail,
        })
        .collect();
    if args.json {
        return print_json(&rows);
    }
    if rows.is_empty() {
        eprintln!("no resources registered in {}", ctx.home.resources_dir().display());
        return Ok(());
    }
    let mut table = Table::new();
    table.load_style(presets::NOTHING);
    table.set_header(["NAME", "KIND", "STATE", "WHERE", "DETAIL"]);
    for row in &rows {
        table.add_row([row.name, row.kind, row.state, &row.locator, &row.detail]);
    }
    println!("{table}");
    Ok(())
}

#[derive(Serialize)]
struct Shown<'a> {
    resource: &'a Resource,
    state: &'static str,
    detail: String,
    reach: String,
    this_machine: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk: Option<Disk>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    labels: std::collections::BTreeMap<String, String>,
}

pub fn show(ctx: &Ctx, args: ShowArgs) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    let probe = probe(ctx, resource);
    let this_machine = ctx.self_name.as_deref() == Some(resource.name.as_str());
    let reach = match resource.kind {
        Kind::Host if this_machine => "this machine; paths are local".to_string(),
        Kind::Host => format!("ssh {}{}", resource.ssh_target(), resource.port.map(|p| format!(" -p {p}")).unwrap_or_default()),
        Kind::Bucket => format!("gcloud storage ... {}", resource.bucket_uri()),
        Kind::Vm => format!(
            "gcloud compute ssh {}{}",
            resource.instance.as_deref().unwrap_or_default(),
            if resource.iap { " --tunnel-through-iap" } else { "" }
        ),
    };
    let (address, labels) = match resource.kind {
        Kind::Vm => match vm_describe(resource) {
            Ok(Some(info)) => (info.ip, info.labels),
            _ => (None, Default::default()),
        },
        _ => (None, Default::default()),
    };
    let disk = if probe.usable() { disk_usage(ctx, resource) } else { None };
    let shown = Shown {
        resource,
        state: probe.state,
        detail: probe.detail,
        reach,
        this_machine,
        address,
        disk,
        labels,
    };
    if args.json {
        return print_json(&shown);
    }
    println!("name:    {}", resource.name);
    println!("kind:    {}", resource.kind.label());
    println!("state:   {} ({})", shown.state, shown.detail);
    println!("where:   {}", resource.locator());
    println!("reach:   {}", shown.reach);
    if let Some(address) = &shown.address {
        println!("address: {address}");
    }
    if let Some(disk) = &shown.disk {
        println!("disk:    {}", disk.summary());
    }
    let capabilities = resource.capabilities();
    if !capabilities.is_empty() {
        println!("can do:  {capabilities}");
    }
    if let Some(description) = &resource.description {
        println!("about:   {description}");
    }
    if let Some(expires) = &resource.expires_at {
        println!("expires: {expires}");
    }
    for (key, value) in &shown.labels {
        println!("label:   {key}={value}");
    }
    Ok(())
}

pub fn check(ctx: &Ctx, args: NameArg) -> Result<()> {
    let resource = ctx.find(&args.name)?;
    let probe = probe(ctx, resource);
    if probe.usable() {
        println!("ok {} {}", resource.name, probe.state);
        Ok(())
    } else {
        eprintln!("{} is {}: {}", resource.name, probe.state, probe.detail);
        Err(Silent.into())
    }
}
