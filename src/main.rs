use std::process::ExitCode;

use clap::Parser;

use resource_tool::cli::Cli;
use resource_tool::commands::{self, Exit, Silent};

fn main() -> ExitCode {
    match commands::run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.is::<Silent>() => ExitCode::FAILURE,
        Err(err) => match err.downcast_ref::<Exit>() {
            Some(Exit(code)) => ExitCode::from(*code),
            None => {
                eprintln!("error: {err:#}");
                ExitCode::FAILURE
            }
        },
    }
}
