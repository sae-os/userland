//! Translate the supported RFC 4254 terminal modes to the SaeOS PTY ABI.
use crate::wire::Reader;
use libsaeos::{Errno, Result, tty};

pub struct Settings<'a> {
    pub term: &'a str,
    size: tty::WindowSize,
    modes: &'a [u8],
}

pub fn size(reader: &mut Reader<'_>) -> Option<tty::WindowSize> {
    let columns = u16::try_from(reader.number()?).ok()?;
    let rows = u16::try_from(reader.number()?).ok()?;
    let x_pixels = u16::try_from(reader.number()?).ok()?;
    let y_pixels = u16::try_from(reader.number()?).ok()?;
    Some(tty::WindowSize {
        columns,
        rows,
        x_pixels,
        y_pixels,
    })
}

impl<'a> Settings<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        let mut reader = Reader::new(bytes);
        let term = core::str::from_utf8(reader.string(64)?).ok()?;
        if !term.bytes().all(|value| {
            value.is_ascii_alphanumeric() || matches!(value, b'_' | b'-' | b'.' | b'+')
        }) {
            return None;
        }
        // A client without `TERM` sends an empty name.
        let term = if term.is_empty() { "dumb" } else { term };
        let mut size = size(&mut reader)?;
        if size.columns == 0 {
            size.columns = 80;
        }
        if size.rows == 0 {
            size.rows = 25;
        }
        let modes = reader.string(1024)?;
        reader.end()?;
        walk_modes(modes, |_, _| {})?;
        Some(Self { term, size, modes })
    }

    pub fn apply(&self, fd: u32) -> Result<()> {
        let mut mode = tty::Termios::get(fd)?;
        let mut local = mode.local_flags();
        let mut input = mode.input_flags();
        let mut output = mode.output_flags();
        walk_modes(self.modes, |opcode, value| match opcode {
            1 => mode = mode.with_control(tty::VINTR, control(value)),
            2 => mode = mode.with_control(tty::VQUIT, control(value)),
            3 => mode = mode.with_control(tty::VERASE, control(value)),
            4 => mode = mode.with_control(tty::VKILL, control(value)),
            5 => mode = mode.with_control(tty::VEOF, control(value)),
            8 => mode = mode.with_control(tty::VSTART, control(value)),
            9 => mode = mode.with_control(tty::VSTOP, control(value)),
            10 => mode = mode.with_control(tty::VSUSP, control(value)),
            13 => mode = mode.with_control(tty::VWERASE, control(value)),
            34 => set(&mut input, tty::INLCR, value),
            35 => set(&mut input, tty::IGNCR, value),
            36 => set(&mut input, tty::ICRNL, value),
            38 => set(&mut input, tty::IXON, value),
            39 => set(&mut input, tty::IXANY, value),
            42 => set(&mut input, tty::IUTF8, value),
            50 => set(&mut local, tty::ISIG, value),
            51 => set(&mut local, tty::ICANON, value),
            53 => set(&mut local, tty::ECHO, value),
            54 => set(&mut local, tty::ECHOE, value),
            55 => set(&mut local, tty::ECHOK, value),
            70 => set(&mut output, tty::OPOST, value),
            72 => set(&mut output, tty::ONLCR, value),
            _ => {}
        })
        .ok_or(Errno::EINVAL)?;
        mode.with_local_flags(local)
            .with_input_flags(input)
            .with_output_flags(output)
            .set_flushing(fd)?;
        tty::set_window_size(fd, self.size)
    }
}

/// A special character; the protocol sends 255 for one that is disabled.
fn control(value: u32) -> u8 {
    if value == 255 { 0 } else { value as u8 }
}

fn set(flags: &mut u32, bit: u32, set: u32) {
    if set != 0 {
        *flags |= bit;
    } else {
        *flags &= !bit;
    }
}

fn walk_modes(bytes: &[u8], mut visit: impl FnMut(u8, u32)) -> Option<()> {
    if bytes.is_empty() {
        return Some(());
    }
    let mut reader = Reader::new(bytes);
    loop {
        match reader.byte()? {
            0 => return reader.end(),
            160..=255 => return Some(()),
            opcode => {
                let value = reader.number()?;
                if matches!(opcode, 1..=5 | 8..=10 | 13) && value > 255 {
                    return None;
                }
                visit(opcode, value);
            }
        }
    }
}
