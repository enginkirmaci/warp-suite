use std::process::ExitCode;

fn main() -> ExitCode {
    match warp_suite_cli::run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("warp-suite: {error:#}");
            ExitCode::from(1)
        }
    }
}
