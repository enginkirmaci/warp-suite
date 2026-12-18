use std::process::ExitCode;

fn main() -> ExitCode {
    match warp_installer::run(std::env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("warp-installer: {error:#}");
            ExitCode::from(1)
        }
    }
}
