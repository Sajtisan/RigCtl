use std::process::ExitCode;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match rigctld::run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rigctld: {} ({})", error.message, error.code);
            ExitCode::FAILURE
        }
    }
}
