//! The `amaru-guard` binary: see [`amaru_guard::cli`].

use std::process::ExitCode;

fn main() -> ExitCode {
    amaru_guard::cli::main()
}
