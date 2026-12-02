use clap::Parser;
use skillmchn::cli::{run_cli, Cli};
use std::process::ExitCode;

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = e.exit_code();
            let _ = e.print();
            return if code == 0 {
                ExitCode::SUCCESS
            } else {
                // Map CLI usage errors to SKILLMCHN's normative exit code 4
                ExitCode::from(4)
            };
        }
    };

    let code = run_cli(cli);
    ExitCode::from(code as u8)
}
