//! `ps`: list processes, from `/proc`.
//!
//! Without options, those of this user on this terminal. `-e` lists all,
//! `-f` shows more about each. The output is that of `ps` on Linux.

#![no_std]
#![no_main]

use libsaeos::accounts::Accounts;
use libsaeos::prelude::*;
use libsaeos::{Args, entry, fs, process, time};

entry!(main);

/// Clock ticks per second in `/proc`.
const TICKS: u64 = 100;
const DAY: u64 = 24 * 60 * 60;

struct Process {
    pid: u64,
    name: String,
    state: String,
    parent: u64,
    terminal: u64,
    /// CPU time, and start time since boot, in ticks.
    time: u64,
    start: u64,
    uid: u32,
}

impl Process {
    fn read(pid: u64) -> Option<Self> {
        let text = fs::read(&format!("/proc/{pid}/stat")).ok()?;
        let text = String::from_utf8_lossy(&text);
        // The name can have spaces and parentheses.
        let (start, rest) = text.rsplit_once(") ")?;
        let (_, name) = start.split_once(" (")?;
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
        Some(Self {
            pid,
            name: name.into(),
            state: (*fields.first()?).into(),
            parent: number(1)?,
            terminal: number(4)?,
            time: number(11)? + number(12)?,
            start: number(19)?,
            uid: effective_uid(pid)?,
        })
    }

    /// The arguments, or the name in brackets if there are none.
    fn command(&self) -> String {
        let arguments = fs::read(&format!("/proc/{}/cmdline", self.pid)).unwrap_or_default();
        let arguments = arguments.strip_suffix(b"\0").unwrap_or(&arguments);
        if arguments.is_empty() {
            return format!("[{}]{}", self.name, self.defunct());
        }
        String::from_utf8_lossy(arguments).replace('\0', " ")
    }

    fn defunct(&self) -> &'static str {
        if self.state == "Z" { " <defunct>" } else { "" }
    }
}

fn effective_uid(pid: u64) -> Option<u32> {
    let text = fs::read(&format!("/proc/{pid}/status")).ok()?;
    let text = String::from_utf8_lossy(&text);
    let ids = text.lines().find_map(|line| line.strip_prefix("Uid:"))?;
    ids.split_whitespace().nth(1)?.parse().ok()
}

/// The name of a terminal by its device number, `?` for none.
fn terminal_name(device: u64) -> String {
    let (major, minor) = (device >> 8 & 0xfff, device & 0xff | device >> 12 & 0xf_ff00);
    match major {
        4 if minor < 64 => format!("tty{minor}"),
        4 => format!("ttyS{}", minor - 64),
        5 if minor == 1 => "console".into(),
        136..=143 => format!("pts/{}", (major - 136) * 256 + minor),
        _ => "?".into(),
    }
}

/// Names and arguments are up to the program: keep them from controlling the
/// terminal.
fn printable(text: &str) -> String {
    text.chars()
        .map(|character| {
            if character.is_control() {
                '?'
            } else {
                character
            }
        })
        .collect()
}

fn hours(seconds: u64) -> String {
    let (days, rest) = (seconds / DAY, seconds % DAY);
    let time = format!("{:02}:{:02}:{:02}", rest / 3600, rest / 60 % 60, rest % 60);
    if days == 0 {
        time
    } else {
        format!("{days}-{time}")
    }
}

struct Clock {
    /// Seconds since 1970.
    boot: u64,
    now: u64,
    /// Ticks since boot.
    uptime: u64,
}

impl Clock {
    fn read() -> Self {
        let text = fs::read_to_string("/proc/stat").unwrap_or_default();
        let boot = text
            .lines()
            .find_map(|line| line.strip_prefix("btime ")?.parse().ok())
            .unwrap_or(0);
        let uptime = time::now() / (time::NANOS_PER_SECOND / TICKS);
        Self {
            boot,
            now: boot + uptime / TICKS,
            uptime,
        }
    }

    /// The time (UTC) if it was today, otherwise the date.
    fn started(&self, process: &Process) -> String {
        let start = self.boot + process.start / TICKS;
        if start / DAY == self.now / DAY {
            format!("{:02}:{:02}", start / 3600 % 24, start / 60 % 60)
        } else {
            let (month, day) = coreutils::month_and_day(start / DAY);
            format!("{month}{day:02}")
        }
    }

    /// The share of one CPU the process used since it started, in percent.
    fn usage(&self, process: &Process) -> u64 {
        // Too short to tell within the first second.
        match self.uptime.saturating_sub(process.start) / TICKS {
            0 => 0,
            seconds => (process.time * 100 / TICKS / seconds).min(99),
        }
    }
}

fn list(all: bool, full: bool) -> Result<()> {
    let own = Process::read(process::id()).ok_or(Errno::ENOENT)?;
    let accounts = Accounts::load().ok();
    let clock = Clock::read();
    if full {
        println!("UID          PID    PPID  C STIME TTY          TIME CMD");
    } else {
        println!("    PID TTY          TIME CMD");
    }
    for entry in fs::read_dir("/proc")? {
        let Ok(pid) = entry.name.parse() else {
            continue;
        };
        // It may have exited since.
        let Some(process) = Process::read(pid) else {
            continue;
        };
        if !all && (process.uid != own.uid || process.terminal != own.terminal) {
            continue;
        }
        let terminal = terminal_name(process.terminal);
        let time = hours(process.time / TICKS);
        if full {
            let user = accounts
                .as_ref()
                .and_then(|accounts| accounts.user_by_id(process.uid))
                .map_or_else(|| format!("{}", process.uid), |user| user.name.clone());
            print!(
                "{user:<8} {pid:>7} {:>7} {:>2} {:<5} ",
                process.parent,
                clock.usage(&process),
                clock.started(&process),
            );
            println!("{terminal:<8} {time:>8} {}", printable(&process.command()));
        } else {
            println!(
                "{pid:>7} {terminal:<8} {time:>8} {}{}",
                printable(&process.name),
                process.defunct()
            );
        }
    }
    Ok(())
}

fn main(_args: Args) -> i32 {
    let (mut all, mut full) = (false, false);
    for argument in coreutils::arguments() {
        let options = argument.strip_prefix('-').unwrap_or("?");
        for option in options.chars() {
            match option {
                'e' | 'A' => all = true,
                'f' => full = true,
                _ => {
                    eprintln!("usage: ps [-ef]");
                    return 1;
                }
            }
        }
    }
    match list(all, full) {
        Ok(()) => 0,
        Err(error) => coreutils::report("ps", "/proc", error),
    }
}
