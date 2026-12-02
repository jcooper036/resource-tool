use anyhow::Result;
use comfy_table::{Table, presets};

use crate::cli::JsonArgs;
use crate::commands::{Ctx, print_json};

pub fn run(ctx: &Ctx, args: JsonArgs) -> Result<()> {
    if args.json {
        return print_json(&ctx.resources);
    }
    if ctx.resources.is_empty() {
        eprintln!("no resources registered in {}", ctx.home.resources_dir().display());
        return Ok(());
    }
    let mut table = Table::new();
    table.load_style(presets::NOTHING);
    table.set_header(["NAME", "KIND", "WHERE", "CAPABILITIES", "NOTES"]);
    for resource in &ctx.resources {
        let mut notes = Vec::new();
        if ctx.self_name.as_deref() == Some(resource.name.as_str()) {
            notes.push("this machine".to_string());
        }
        if resource.default {
            notes.push("default bucket".to_string());
        }
        if let Some(expires) = &resource.expires_at {
            notes.push(format!("expires {expires}"));
        }
        if let Some(description) = &resource.description {
            notes.push(description.clone());
        }
        table.add_row([
            resource.name.clone(),
            resource.kind.label().to_string(),
            resource.locator(),
            resource.capabilities(),
            notes.join("; "),
        ]);
    }
    println!("{table}");
    Ok(())
}
