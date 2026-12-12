//! Process 1 in a container.
//!
//! A container started without `--init` runs `amaru` as process 1. Every
//! process whose parent exits is handed to process 1, which has to wait for
//! it when it ends, or it stays a zombie: agents leave such processes
//! behind (a command they started in its own session, a `gh` or `git` their
//! shell did not wait for). Process 1 also gets no default signal actions,
//! so a `SIGTERM` it does not handle is ignored.
//!
//! So when `amaru` finds itself process 1, it starts itself again as its
//! only child and stays behind as a small init: it passes the stop signals
//! on to the daemon, reaps every process handed to it, and exits as the
//! daemon does.

use nix::{
    errno::Errno,
    sys::{
        signal::{SigSet, Signal, kill},
        wait::{WaitPidFlag, WaitStatus, waitpid},
    },
    unistd::Pid,
};
use std::process::{Command, ExitCode};

/// The signals passed on to the daemon.
const FORWARDED: [Signal; 6] = [
    Signal::SIGTERM,
    Signal::SIGINT,
    Signal::SIGHUP,
    Signal::SIGQUIT,
    Signal::SIGUSR1,
    Signal::SIGUSR2,
];

/// When this process is process 1, run the daemon as a child and reap
/// orphans until it exits; its exit code is returned then. `None` means
/// this process is not process 1 and goes on as usual.
pub fn supervise() -> Option<ExitCode> {
    (std::process::id() == 1).then(|| match run() {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("amaru (process 1): {e}");
            ExitCode::FAILURE
        }
    })
}

#[expect(
    clippy::disallowed_methods,
    reason = "process 1 supervises the daemon before any async runtime starts"
)]
fn run() -> Result<u8, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot find itself: {e}"))?;
    let child = Command::new(&exe)
        .args(std::env::args_os().skip(1))
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
    let daemon = Pid::from_raw(i32::try_from(child.id()).map_err(|e| e.to_string())?);
    // The signals wait in a queue from now on. One that came before was
    // dropped (process 1 ignores signals without a handler), which loses
    // nothing: the reaping below runs before the first wait.
    let mut signals = SigSet::empty();
    signals.add(Signal::SIGCHLD);
    for signal in FORWARDED {
        signals.add(signal);
    }
    signals
        .thread_block()
        .map_err(|e| format!("cannot block signals: {e}"))?;
    loop {
        if let Some(code) = reap(daemon) {
            return Ok(code);
        }
        match signals.wait() {
            Ok(Signal::SIGCHLD) => {}
            Ok(signal) => {
                // The daemon may be gone already; the next reap tells.
                let _ = kill(daemon, signal);
            }
            Err(e) => return Err(format!("cannot wait for signals: {e}")),
        }
    }
}

/// Wait for every child that has ended. The daemon's exit code once it has
/// ended: its own, or 128 plus the signal that killed it.
fn reap(daemon: Pid) -> Option<u8> {
    let mut exit = None;
    loop {
        match waitpid(Pid::from_raw(-1), Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::Exited(pid, code)) if pid == daemon => {
                exit = Some(u8::try_from(code).unwrap_or(1));
            }
            Ok(WaitStatus::Signaled(pid, signal, _)) if pid == daemon => {
                exit = Some(128_u8.saturating_add(u8::try_from(signal as i32).unwrap_or(0)));
            }
            Ok(WaitStatus::StillAlive) => return exit,
            Ok(_) | Err(Errno::EINTR) => {}
            // No child at all is left.
            Err(_) => return exit.or(Some(1)),
        }
    }
}
