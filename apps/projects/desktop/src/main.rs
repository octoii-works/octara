//! Launch Octara Projects with `cargo run -p octara-projects-desktop`.

use std::process::ExitCode;

fn main() -> ExitCode {
    match octara_projects_desktop::app().and_then(|app| octara_host_native::run_app(app).map_err(|error| error.to_string())) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("octara-projects: {error}");
            ExitCode::FAILURE
        }
    }
}
