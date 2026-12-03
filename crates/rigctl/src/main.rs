mod cli;

use std::{io, process::ExitCode};

fn main() -> ExitCode {
    ExitCode::from(cli::run(
        std::env::args_os().skip(1),
        io::stdout().lock(),
        io::stderr().lock(),
    ))
}
