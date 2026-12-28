//! Spawning helpers shared by the suite's apps and engine crates.
//!
//! Every release app is a Windows GUI-subsystem executable, so it has no
//! console to hand down. Windows opens a fresh console window for every
//! console-subsystem child (git, gh, cmd, dsh, opencode, …) spawned without
//! `CREATE_NO_WINDOW`; one unguarded background read flashes a command window.
//! [`hide_console`] is the one definition every caller routes through, so the
//! apps and the kit cannot drift on the flag.

use std::process::Command;

/// Suppress the console window a GUI parent would otherwise open on Windows.
///
/// Call this on a command before it is spawned. On other platforms it does
/// nothing; the command's program, arguments and environment stay unchanged.
pub fn hide_console(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hiding_the_console_keeps_the_command_intact() {
        let mut command = Command::new("git");
        command.arg("--version");
        hide_console(&mut command);
        assert_eq!(command.get_program(), "git");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            vec!["--version"],
            "the helper only sets the Windows creation flag"
        );
    }
}
