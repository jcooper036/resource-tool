use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

use crate::spec::Kind;

#[derive(Parser)]
#[command(
    name = "res",
    version,
    about = "Identify resources (machines, buckets, VMs) and move files and commands between them",
    arg_required_else_help = true
)]
pub struct Cli {
    #[arg(
        long,
        global = true,
        env = "RES_HOME",
        help = "State directory (default ~/.res)"
    )]
    pub home: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    #[command(about = "Print the name of the registered host this machine is")]
    Whoami(JsonArgs),
    #[command(about = "List registered resources (no network)")]
    Registry(JsonArgs),
    #[command(visible_alias = "ls", about = "Probe every resource and show whether it is usable now")]
    Status(JsonArgs),
    #[command(about = "Diagnose one resource: spec, live probe, how it is reached")]
    Show(ShowArgs),
    #[command(about = "Exit 0 only if the resource is usable right now")]
    Check(NameArg),
    #[command(about = "Make a resource usable (start a stopped VM) and print where to reach it")]
    Ensure(EnsureArgs),
    #[command(about = "Run a command on a host or VM")]
    Run(RunArgs),
    #[command(about = "Copy files between this machine, hosts, VMs and buckets")]
    Cp(CpArgs),
    #[command(about = "Upload files to the default bucket and print their gs:// URLs")]
    Put(PutArgs),
    #[command(about = "Register a resource")]
    Add(AddArgs),
    #[command(about = "Unregister a resource (does not touch the resource itself)")]
    Remove(NameArg),
    #[command(about = "Create, list and delete short-lived VMs")]
    Vm(VmArgs),
    #[command(about = "Rebuild and reinstall res from its source checkout")]
    Update,
}

#[derive(Args)]
pub struct JsonArgs {
    #[arg(long, help = "Print JSON to stdout")]
    pub json: bool,
}

#[derive(Args)]
pub struct NameArg {
    pub name: String,
}

#[derive(Args)]
pub struct ShowArgs {
    pub name: String,
    #[arg(long, help = "Print one JSON object")]
    pub json: bool,
}

#[derive(Args)]
pub struct EnsureArgs {
    pub name: String,
    #[arg(
        long,
        help = "Seconds to wait (default 5 for a host, 180 for a VM)"
    )]
    pub timeout: Option<u64>,
}

#[derive(Args)]
pub struct RunArgs {
    pub name: String,
    #[arg(long, help = "Print the command instead of running it")]
    pub dry_run: bool,
    #[arg(last = true, required = true, value_name = "COMMAND")]
    pub command: Vec<String>,
}

#[derive(Args)]
pub struct CpArgs {
    #[arg(help = "NAME:path, gs://..., or a local path")]
    pub src: String,
    #[arg(help = "NAME:path, gs://..., or a local path; a trailing / means into that directory")]
    pub dst: String,
    #[arg(short, long, help = "Copy a directory")]
    pub recursive: bool,
    #[arg(short, long, help = "Overwrite an existing destination")]
    pub force: bool,
    #[arg(long, help = "Print the commands instead of running them")]
    pub dry_run: bool,
}

#[derive(Args)]
pub struct PutArgs {
    #[arg(required = true)]
    pub files: Vec<PathBuf>,
    #[arg(long, help = "Bucket resource to use (default: the one marked default)")]
    pub bucket: Option<String>,
    #[arg(long, help = "Project folder in the bucket (default: the git repo or directory name)")]
    pub project: Option<String>,
    #[arg(long, conflicts_with = "project", help = "Exact folder in the bucket, replacing <project>/<date>")]
    pub path: Option<String>,
    #[arg(long, help = "Print the commands instead of running them")]
    pub dry_run: bool,
}

#[derive(Args)]
pub struct AddArgs {
    pub name: String,
    #[arg(long, value_enum)]
    pub kind: Kind,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long, help = "host: ssh target (tailnet name, DNS name or IP)")]
    pub address: Option<String>,
    #[arg(long, help = "host: ssh user")]
    pub user: Option<String>,
    #[arg(long, help = "host: ssh port")]
    pub port: Option<u16>,
    #[arg(long = "hostname", help = "host: a name this machine reports for itself (repeatable)")]
    pub hostnames: Vec<String>,
    #[arg(long, help = "bucket: gs://name")]
    pub uri: Option<String>,
    #[arg(long, help = "bucket: the default for `res put`")]
    pub default: bool,
    #[arg(long, help = "vm: instance name")]
    pub instance: Option<String>,
    #[arg(long, help = "vm: GCP project")]
    pub project: Option<String>,
    #[arg(long, help = "vm: GCP zone")]
    pub zone: Option<String>,
    #[arg(long, help = "vm: reach through Identity-Aware Proxy")]
    pub iap: bool,
    #[arg(long)]
    pub cpus: Option<u32>,
    #[arg(long)]
    pub memory_gb: Option<u32>,
    #[arg(long)]
    pub disk_gb: Option<u32>,
    #[arg(long)]
    pub gpu: Option<String>,
}

#[derive(Args)]
pub struct VmArgs {
    #[command(subcommand)]
    pub action: VmAction,
}

#[derive(Subcommand)]
pub enum VmAction {
    #[command(about = "Create a VM that deletes itself after --ttl")]
    Create(VmCreateArgs),
    #[command(about = "List VMs created by res in the configured project")]
    Ls(JsonArgs),
    #[command(about = "Delete a VM created by res and unregister it")]
    Rm(VmRmArgs),
    #[command(about = "Unregister VMs that no longer exist")]
    Prune,
}

#[derive(Args)]
pub struct VmCreateArgs {
    #[arg(help = "Resource name; the instance is res-<name>")]
    pub name: String,
    #[arg(long, help = "Lifetime before the VM deletes itself, such as 2h (required; capped by config vm.max_ttl)")]
    pub ttl: String,
    #[arg(long, help = "Machine type (default from config)")]
    pub machine_type: Option<String>,
    #[arg(long, help = "Boot disk size in GB (default from config)")]
    pub disk_gb: Option<u32>,
    #[arg(long, value_name = "TYPE:COUNT", help = "Attach GPUs, e.g. nvidia-tesla-t4:1 (refused unless config vm.allow_gpu)")]
    pub gpu: Option<String>,
    #[arg(long, help = "Use a standard (non-preemptible) VM")]
    pub no_spot: bool,
    #[arg(long, help = "Print the command instead of running it")]
    pub dry_run: bool,
}

#[derive(Args)]
pub struct VmRmArgs {
    pub name: String,
    #[arg(long, help = "Print the command instead of running it")]
    pub dry_run: bool,
}
