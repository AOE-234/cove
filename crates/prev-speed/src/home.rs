//! Windows keep saved versions, lists and settings in the home folder, so no
//! measurement runs in the one it was started with: it starts itself again in
//! an empty one, which goes when it ends.

use std::env;
use std::path::Path;
use std::process::Command;

const SCRATCH: &str = "PREV_SPEED_HOME";

/// Lets `command` run in `home`, a scratch folder.
pub fn run_in<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command.env("HOME", home).env(SCRATCH, home)
}

pub fn is_scratch() -> bool {
    env::var_os(SCRATCH).is_some_and(|scratch| env::var_os("HOME") == Some(scratch))
}

pub fn start_again() -> ! {
    let home = tempfile::tempdir().expect("a scratch home folder");
    let mut again = Command::new(env::current_exe().expect("prev-speed path"));
    let status = run_in(again.args(env::args_os().skip(1)), home.path()).status();
    drop(home);
    std::process::exit(status.ok().and_then(|status| status.code()).unwrap_or(1));
}
