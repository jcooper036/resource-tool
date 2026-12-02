pub mod add;
pub mod cp;
pub mod ensure;
pub mod registry;
pub mod run;
pub mod status;
pub mod update;
pub mod vm;
pub mod whoami;

use std::fmt;

use anyhow::{Result, bail};
use serde::Serialize;

use crate::cli::{Cli, Command, VmAction};
use crate::config::Config;
use crate::home::Home;
use crate::probe;
use crate::spec::{self, Resource};

/// Failure whose message has already been printed.
#[derive(Debug)]
pub struct Silent;

impl fmt::Display for Silent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("failed")
    }
}

impl std::error::Error for Silent {}

/// Exit with this code and no message (a remote command's own exit status).
#[derive(Debug)]
pub struct Exit(pub u8);

impl fmt::Display for Exit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exit {}", self.0)
    }
}

impl std::error::Error for Exit {}

pub struct Ctx {
    pub home: Home,
    pub resources: Vec<Resource>,
    pub config: Config,
    /// The registered host this machine is, if any.
    pub self_name: Option<String>,
}

impl Ctx {
    pub fn open(home: Home) -> Result<Self> {
        home.ensure()?;
        let resources = spec::load_all(&home.resources_dir())?;
        let config = Config::load(&home.config_path())?;
        let self_name = probe::find_self(&resources);
        Ok(Self {
            home,
            resources,
            config,
            self_name,
        })
    }

    pub fn find(&self, name: &str) -> Result<&Resource> {
        match self.resources.iter().find(|r| r.name == name) {
            Some(resource) => Ok(resource),
            None => {
                let known: Vec<&str> = self.resources.iter().map(|r| r.name.as_str()).collect();
                bail!(
                    "no resource '{name}' (registered: {}). `res registry` lists them",
                    if known.is_empty() { "none".to_string() } else { known.join(", ") }
                )
            }
        }
    }
}

pub fn print_json<T: Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

pub fn run(cli: Cli) -> Result<()> {
    if matches!(cli.command, Command::Update) {
        return update::run();
    }
    let ctx = Ctx::open(Home::resolve(cli.home)?)?;
    match cli.command {
        Command::Update => unreachable!("handled before state is opened"),
        Command::Whoami(args) => whoami::run(&ctx, args),
        Command::Registry(args) => registry::run(&ctx, args),
        Command::Status(args) => status::status(&ctx, args),
        Command::Show(args) => status::show(&ctx, args),
        Command::Check(args) => status::check(&ctx, args),
        Command::Ensure(args) => ensure::run(&ctx, args),
        Command::Run(args) => run::run(&ctx, args),
        Command::Cp(args) => cp::cp(&ctx, args),
        Command::Put(args) => cp::put(&ctx, args),
        Command::Add(args) => add::add(&ctx, args),
        Command::Remove(args) => add::remove(&ctx, args),
        Command::Vm(args) => match args.action {
            VmAction::Create(a) => vm::create(&ctx, a),
            VmAction::Ls(a) => vm::ls(&ctx, a),
            VmAction::Rm(a) => vm::rm(&ctx, a),
            VmAction::Prune => vm::prune(&ctx),
        },
    }
}
