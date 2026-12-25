//! Shared by the tools in `src/bin`.

#![no_std]

extern crate alloc;

pub mod bav;
pub mod http;
pub mod wav;

use libsaeos::prelude::*;

/// Report `error` for `path` like the Unix tools do and return exit code 1.
pub fn report(tool: &str, path: &str, error: Errno) -> i32 {
    eprintln!("{tool}: {path}: {error}");
    1
}

/// Read until `buffer` is full or the file ends; returns the bytes read.
pub fn read_full(file: &mut libsaeos::io::File, buffer: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match file.read(&mut buffer[filled..])? {
            0 => break,
            count => filled += count,
        }
    }
    Ok(filled)
}

/// The arguments after the program name.
pub fn arguments() -> Vec<&'static str> {
    libsaeos::env::args().skip(1).collect()
}

/// The month and the day of the month, `days` after 1 January 1970.
pub fn month_and_day(days: u64) -> (&'static str, u64) {
    let mut day = days;
    let mut year = 1970u32;
    let mut leap;
    loop {
        leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days_in_year = 365 + u64::from(leap);
        if day < days_in_year {
            break;
        }
        day -= days_in_year;
        year += 1;
    }

    let months = [
        ("Jan", 31),
        ("Feb", 28 + u64::from(leap)),
        ("Mar", 31),
        ("Apr", 30),
        ("May", 31),
        ("Jun", 30),
        ("Jul", 31),
        ("Aug", 31),
        ("Sep", 30),
        ("Oct", 31),
        ("Nov", 30),
        ("Dec", 31),
    ];
    for (month, days_in_month) in months {
        if day < days_in_month {
            return (month, day + 1);
        }
        day -= days_in_month;
    }
    unreachable!("day of year must fall within a month")
}
