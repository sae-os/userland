//! `reset`: recover a terminal that a program left in a strange state.

#![no_std]
#![no_main]

use libsaeos::{Args, entry, eprintln, io, tty};

entry!(main);

fn main(_args: Args) -> i32 {
    // Any of these may be redirected; use the first that is a terminal.
    let Some((fd, settings)) = [2, 1, 0]
        .into_iter()
        .find_map(|fd| Some((fd, tty::Termios::get(fd).ok()?)))
    else {
        eprintln!("reset: not a terminal");
        return 1;
    };
    // Raw settings turn flow control off, so output stopped by ^S resumes.
    if let Err(error) = settings
        .raw()
        .set(fd)
        .and_then(|()| settings.sane().set(fd))
    {
        eprintln!("reset: {error}");
        return 1;
    }
    // RIS resets colors, character sets, modes, and the screen.
    i32::from(io::write_all(fd, b"\x1bc\x1b[3J").is_err())
}
