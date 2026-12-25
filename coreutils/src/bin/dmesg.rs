//! `dmesg`: print the kernel log.
//!
//! `-w` keeps waiting for new messages, `-C` clears the log for later calls,
//! and `-n LEVEL` prints only messages below LEVEL (1 to 8) on the console.

#![no_std]
#![no_main]

extern crate alloc;

use libsaeos::klog::{self, Reader, Record};
use libsaeos::prelude::*;
use libsaeos::{Args, entry};

entry!(main);

fn print(record: &Record) {
    let seconds = record.microseconds / 1_000_000;
    let fraction = record.microseconds % 1_000_000;
    for line in record.text.split('\n') {
        print!("[{seconds:5}.{fraction:06}] ");
        if let Some(caller) = &record.caller {
            print!("[{caller:>8}] ");
        }
        println!("{line}");
    }
}

fn show(follow: bool) -> Result<()> {
    let mut reader = Reader::open(follow)?;
    while let Some(record) = reader.next_record()? {
        print(&record);
        if follow {
            libsaeos::io::flush();
        }
    }
    Ok(())
}

fn main(_args: Args) -> i32 {
    let arguments = coreutils::arguments();
    let (action, result) = match arguments.as_slice() {
        [] => ("read kernel log", show(false)),
        ["-w"] => ("read kernel log", show(true)),
        ["-C"] => ("clear kernel log", klog::clear()),
        ["-n", level] => {
            let Some(level) = level.parse().ok().filter(|level| (1..=8).contains(level)) else {
                eprintln!("dmesg: level must be 1 to 8, not '{level}'");
                return 1;
            };
            ("set console level", klog::set_console_level(level))
        }
        _ => {
            eprintln!("usage: dmesg [-w | -C | -n LEVEL]");
            return 1;
        }
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("dmesg: {action}: {error}");
            1
        }
    }
}
