//! Pure interactive line editor with command history and ANSI/VT100 redraw.
//!
//! Operates on raw terminal input bytes and emits output bytes to write to the
//! terminal. Has no OS dependencies so it is tested directly in `tools/host-tests`.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const MAX_HISTORY: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditEvent {
    /// Still editing; write any output bytes and keep reading.
    Continue,
    /// User pressed Enter; command line is ready.
    Submit(String),
    /// User pressed Ctrl-C; discard line and set `$? = 130`.
    Interrupted,
    /// User pressed Ctrl-D on an empty line (EOF).
    Eof,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EscState {
    None,
    Esc,
    Csi,
    Ss3,
}

pub struct History {
    entries: VecDeque<String>,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    pub const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
        }
    }

    pub fn push(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.entries.back().map(String::as_str) == Some(trimmed) {
            return;
        }
        if self.entries.len() >= MAX_HISTORY {
            self.entries.pop_front();
        }
        self.entries.push_back(String::from(trimmed));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, index: usize) -> Option<&str> {
        self.entries.get(index).map(String::as_str)
    }
}

pub struct LineEditor {
    prompt: String,
    /// Terminal width. Longer lines continue on the next row.
    columns: usize,
    buf: String,
    /// Byte offset in `buf` (always on a UTF-8 char boundary).
    cursor: usize,
    /// Current history browse index (`None` = editing live draft).
    history_pos: Option<usize>,
    /// Saved live draft while browsing history.
    draft: String,
    esc: EscState,
    csi_buf: Vec<u8>,
    utf8_buf: [u8; 4],
    utf8_len: u8,
    utf8_expected: u8,
}

impl LineEditor {
    /// Edit after `prompt` on a terminal `columns` wide (0 if unknown).
    pub fn new(prompt: String, columns: usize) -> Self {
        Self {
            prompt,
            columns: Self::width(columns),
            buf: String::new(),
            cursor: 0,
            history_pos: None,
            draft: String::new(),
            esc: EscState::None,
            csi_buf: Vec::new(),
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_expected: 0,
        }
    }

    fn width(columns: usize) -> usize {
        if columns == 0 { usize::MAX } else { columns }
    }

    /// The terminal is `columns` wide now (0 if unknown). This expects it to
    /// have wrapped the line anew.
    pub fn resize(&mut self, columns: usize) {
        self.columns = Self::width(columns);
    }

    #[allow(dead_code)]
    pub fn buffer(&self) -> &str {
        &self.buf
    }

    #[allow(dead_code)]
    pub fn cursor_chars(&self) -> usize {
        self.buf[..self.cursor].chars().count()
    }

    /// Show the prompt and an empty line.
    pub fn start(&self, out: &mut Vec<u8>) {
        self.redraw_full(out);
    }

    /// Screen cells from the start of the prompt to byte `index` of the line.
    fn cells(&self, index: usize) -> usize {
        self.prompt.chars().count() + self.buf[..index].chars().count()
    }

    /// Move the terminal cursor between two cell positions of this line.
    fn move_cursor(&self, from: usize, to: usize, out: &mut Vec<u8>) {
        let (from_row, from_column) = (from / self.columns, from % self.columns);
        let (to_row, to_column) = (to / self.columns, to % self.columns);
        let mut step = |count: usize, direction: char| match count {
            0 => {}
            1 => out.extend_from_slice(format!("\x1b[{direction}").as_bytes()),
            _ => out.extend_from_slice(format!("\x1b[{count}{direction}").as_bytes()),
        };
        step(from_row.saturating_sub(to_row), 'A');
        step(to_row.saturating_sub(from_row), 'B');
        step(from_column.saturating_sub(to_column), 'D');
        step(to_column.saturating_sub(from_column), 'C');
    }

    /// A terminal waits at the right margin after filling a row. Go on to the
    /// next row, so the cursor is where `move_cursor` expects it.
    fn finish_row(&self, out: &mut Vec<u8>) {
        let end = self.cells(self.buf.len());
        if end != 0 && end.is_multiple_of(self.columns) {
            out.extend_from_slice(b" \r");
        }
    }

    /// Redraw the line from the cursor on, with `old_end` the cell where it
    /// ended before, and leave the cursor in place.
    fn redraw_tail(&self, old_end: usize, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.buf.as_bytes()[self.cursor..]);
        self.finish_row(out);
        let end = self.cells(self.buf.len());
        if old_end / self.columns > end / self.columns {
            out.extend_from_slice(b"\x1b[J");
        } else if old_end > end {
            out.extend_from_slice(b"\x1b[K");
        }
        self.move_cursor(end, self.cells(self.cursor), out);
    }

    /// Leave the line: start a new row below all of it.
    fn finish_line(&self, note: &[u8], out: &mut Vec<u8>) {
        let end = self.cells(self.buf.len());
        if self.cells(self.cursor) / self.columns != end / self.columns {
            self.move_cursor(self.cells(self.cursor), end, out);
        }
        out.extend_from_slice(note);
        if !note.is_empty() || end == 0 || !end.is_multiple_of(self.columns) {
            out.push(b'\n');
        }
    }

    /// Feed one raw input byte; appends any terminal redraw bytes to `out`.
    pub fn feed(&mut self, byte: u8, history: &History, out: &mut Vec<u8>) -> EditEvent {
        match self.esc {
            EscState::None => self.feed_normal(byte, history, out),
            EscState::Esc => self.feed_esc(byte, out),
            EscState::Csi => self.feed_csi(byte, history, out),
            EscState::Ss3 => self.feed_ss3(byte, history, out),
        }
    }

    fn feed_normal(&mut self, byte: u8, history: &History, out: &mut Vec<u8>) -> EditEvent {
        // Complete any in-progress multi-byte UTF-8 sequence.
        if self.utf8_expected > 0 {
            if byte & 0xc0 == 0x80 {
                self.utf8_buf[self.utf8_len as usize] = byte;
                self.utf8_len += 1;
                if self.utf8_len == self.utf8_expected {
                    let len = self.utf8_len as usize;
                    self.utf8_len = 0;
                    self.utf8_expected = 0;
                    if let Ok(s) = core::str::from_utf8(&self.utf8_buf[..len])
                        && let Some(ch) = s.chars().next()
                    {
                        self.insert_char(ch, out);
                    }
                }
                return EditEvent::Continue;
            }
            self.utf8_len = 0;
            self.utf8_expected = 0;
        }

        match byte {
            b'\r' | b'\n' => {
                self.finish_line(b"", out);
                EditEvent::Submit(core::mem::take(&mut self.buf))
            }
            0x03 => {
                // Ctrl-C
                self.finish_line(b"^C", out);
                self.buf.clear();
                self.cursor = 0;
                EditEvent::Interrupted
            }
            0x04 => {
                // Ctrl-D: EOF on empty line, delete-under-cursor mid-line.
                if self.buf.is_empty() {
                    EditEvent::Eof
                } else {
                    self.delete_under_cursor(out);
                    EditEvent::Continue
                }
            }
            0x01 => {
                // Ctrl-A: Home
                self.move_home(out);
                EditEvent::Continue
            }
            0x02 => {
                // Ctrl-B: Left
                self.move_left(out);
                EditEvent::Continue
            }
            0x05 => {
                // Ctrl-E: End
                self.move_end(out);
                EditEvent::Continue
            }
            0x06 => {
                // Ctrl-F: Right
                self.move_right(out);
                EditEvent::Continue
            }
            0x08 | 0x7f => {
                // Backspace / DEL
                self.backspace(out);
                EditEvent::Continue
            }
            0x0b => {
                // Ctrl-K: kill to end of line
                if self.cursor < self.buf.len() {
                    let old_end = self.cells(self.buf.len());
                    self.buf.truncate(self.cursor);
                    self.redraw_tail(old_end, out);
                }
                EditEvent::Continue
            }
            0x0c => {
                // Ctrl-L: clear screen and redraw prompt + line
                out.extend_from_slice(b"\x1b[2J\x1b[H");
                self.redraw_full(out);
                EditEvent::Continue
            }
            0x0e => {
                // Ctrl-N: history next
                self.history_next(history, out);
                EditEvent::Continue
            }
            0x10 => {
                // Ctrl-P: history prev
                self.history_prev(history, out);
                EditEvent::Continue
            }
            0x15 => {
                // Ctrl-U: kill to start of line
                if self.cursor > 0 {
                    self.kill_back_to(0, out);
                }
                EditEvent::Continue
            }
            0x17 => {
                // Ctrl-W: kill previous word
                self.kill_prev_word(out);
                EditEvent::Continue
            }
            0x1b => {
                self.esc = EscState::Esc;
                EditEvent::Continue
            }
            0x20..=0x7e => {
                self.insert_char(byte as char, out);
                EditEvent::Continue
            }
            b if b >= 0xc0 => {
                let expected = if b & 0xe0 == 0xc0 {
                    2
                } else if b & 0xf0 == 0xe0 {
                    3
                } else if b & 0xf8 == 0xf0 {
                    4
                } else {
                    0
                };
                if expected > 0 {
                    self.utf8_buf[0] = b;
                    self.utf8_len = 1;
                    self.utf8_expected = expected;
                }
                EditEvent::Continue
            }
            _ => EditEvent::Continue,
        }
    }

    fn feed_esc(&mut self, byte: u8, out: &mut Vec<u8>) -> EditEvent {
        match byte {
            b'[' => {
                self.esc = EscState::Csi;
                self.csi_buf.clear();
            }
            b'O' => {
                self.esc = EscState::Ss3;
            }
            b'b' | b'B' => {
                self.esc = EscState::None;
                self.move_word_left(out);
            }
            b'f' | b'F' => {
                self.esc = EscState::None;
                self.move_word_right(out);
            }
            0x7f | 0x08 => {
                self.esc = EscState::None;
                self.kill_prev_word(out);
            }
            _ => {
                self.esc = EscState::None;
            }
        }
        EditEvent::Continue
    }

    fn feed_ss3(&mut self, byte: u8, history: &History, out: &mut Vec<u8>) -> EditEvent {
        self.esc = EscState::None;
        match byte {
            b'A' => self.history_prev(history, out),
            b'B' => self.history_next(history, out),
            b'C' => self.move_right(out),
            b'D' => self.move_left(out),
            b'H' => self.move_home(out),
            b'F' => self.move_end(out),
            _ => {}
        }
        EditEvent::Continue
    }

    fn feed_csi(&mut self, byte: u8, history: &History, out: &mut Vec<u8>) -> EditEvent {
        if (0x40..=0x7e).contains(&byte) {
            self.esc = EscState::None;
            let params = core::mem::take(&mut self.csi_buf);
            match (params.as_slice(), byte) {
                (b"", b'A') => self.history_prev(history, out),
                (b"", b'B') => self.history_next(history, out),
                (b"", b'C') => self.move_right(out),
                (b"", b'D') => self.move_left(out),
                (b"1;5", b'C') | (b"1;3", b'C') => self.move_word_right(out),
                (b"1;5", b'D') | (b"1;3", b'D') => self.move_word_left(out),
                (b"", b'H') | (b"1", b'~') | (b"7", b'~') => self.move_home(out),
                (b"", b'F') | (b"4", b'~') | (b"8", b'~') => self.move_end(out),
                (b"3", b'~') => self.delete_under_cursor(out),
                _ => {}
            }
        } else if self.csi_buf.len() < 16 {
            self.csi_buf.push(byte);
        } else {
            self.esc = EscState::None;
            self.csi_buf.clear();
        }
        EditEvent::Continue
    }

    fn insert_char(&mut self, ch: char, out: &mut Vec<u8>) {
        let mut encoded = [0u8; 4];
        let s = ch.encode_utf8(&mut encoded);
        if self.cursor == self.buf.len() {
            // Fast path at EOL: clean plain echo with zero ANSI noise.
            self.buf.push(ch);
            self.cursor = self.buf.len();
            out.extend_from_slice(s.as_bytes());
            self.finish_row(out);
        } else {
            self.buf.insert(self.cursor, ch);
            self.cursor += s.len();
            out.extend_from_slice(s.as_bytes());
            self.redraw_tail(0, out);
        }
    }

    fn prev_char_boundary(&self, idx: usize) -> usize {
        if idx == 0 {
            return 0;
        }
        let mut i = idx - 1;
        while i > 0 && !self.buf.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn next_char_boundary(&self, idx: usize) -> usize {
        if idx >= self.buf.len() {
            return self.buf.len();
        }
        let mut i = idx + 1;
        while i < self.buf.len() && !self.buf.is_char_boundary(i) {
            i += 1;
        }
        i
    }

    fn backspace(&mut self, out: &mut Vec<u8>) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.prev_char_boundary(self.cursor);
        let old = self.cells(self.cursor);
        if self.cursor == self.buf.len() && !old.is_multiple_of(self.columns) {
            self.buf.truncate(prev);
            self.cursor = prev;
            out.extend_from_slice(b"\x08 \x08");
        } else {
            self.kill_back_to(prev, out);
        }
    }

    /// Remove the text between byte `start` and the cursor.
    fn kill_back_to(&mut self, start: usize, out: &mut Vec<u8>) {
        let old_end = self.cells(self.buf.len());
        self.move_cursor(self.cells(self.cursor), self.cells(start), out);
        self.buf.drain(start..self.cursor);
        self.cursor = start;
        self.redraw_tail(old_end, out);
    }

    fn delete_under_cursor(&mut self, out: &mut Vec<u8>) {
        if self.cursor >= self.buf.len() {
            return;
        }
        let next = self.next_char_boundary(self.cursor);
        let old_end = self.cells(self.buf.len());
        self.buf.drain(self.cursor..next);
        self.redraw_tail(old_end, out);
    }

    fn move_to(&mut self, index: usize, out: &mut Vec<u8>) {
        self.move_cursor(self.cells(self.cursor), self.cells(index), out);
        self.cursor = index;
    }

    fn move_left(&mut self, out: &mut Vec<u8>) {
        self.move_to(self.prev_char_boundary(self.cursor), out);
    }

    fn move_right(&mut self, out: &mut Vec<u8>) {
        self.move_to(self.next_char_boundary(self.cursor), out);
    }

    fn move_home(&mut self, out: &mut Vec<u8>) {
        self.move_to(0, out);
    }

    fn move_end(&mut self, out: &mut Vec<u8>) {
        self.move_to(self.buf.len(), out);
    }

    fn move_word_left(&mut self, out: &mut Vec<u8>) {
        let mut pos = self.cursor;
        while pos > 0 {
            let prev = self.prev_char_boundary(pos);
            if self.buf[prev..pos] != *" " {
                break;
            }
            pos = prev;
        }
        while pos > 0 {
            let prev = self.prev_char_boundary(pos);
            if self.buf[prev..pos] == *" " {
                break;
            }
            pos = prev;
        }
        self.move_to(pos, out);
    }

    fn move_word_right(&mut self, out: &mut Vec<u8>) {
        let mut pos = self.cursor;
        while pos < self.buf.len() {
            let next = self.next_char_boundary(pos);
            if self.buf[pos..next] == *" " {
                break;
            }
            pos = next;
        }
        while pos < self.buf.len() {
            let next = self.next_char_boundary(pos);
            if self.buf[pos..next] != *" " {
                break;
            }
            pos = next;
        }
        self.move_to(pos, out);
    }

    fn kill_prev_word(&mut self, out: &mut Vec<u8>) {
        if self.cursor == 0 {
            return;
        }
        let mut start = self.cursor;
        while start > 0 {
            let prev = self.prev_char_boundary(start);
            if self.buf[prev..start] != *" " {
                break;
            }
            start = prev;
        }
        while start > 0 {
            let prev = self.prev_char_boundary(start);
            if self.buf[prev..start] == *" " {
                break;
            }
            start = prev;
        }
        self.kill_back_to(start, out);
    }

    fn history_prev(&mut self, history: &History, out: &mut Vec<u8>) {
        if history.is_empty() {
            return;
        }
        let next_idx = match self.history_pos {
            None => {
                self.draft = self.buf.clone();
                history.len() - 1
            }
            Some(0) => return,
            Some(i) => i - 1,
        };
        self.history_pos = Some(next_idx);
        if let Some(entry) = history.get(next_idx) {
            self.replace_line(String::from(entry), out);
        }
    }

    fn history_next(&mut self, history: &History, out: &mut Vec<u8>) {
        let Some(idx) = self.history_pos else {
            return;
        };
        let line = if idx + 1 >= history.len() {
            self.history_pos = None;
            core::mem::take(&mut self.draft)
        } else {
            self.history_pos = Some(idx + 1);
            history.get(idx + 1).map(String::from).unwrap_or_default()
        };
        self.replace_line(line, out);
    }

    fn replace_line(&mut self, line: String, out: &mut Vec<u8>) {
        let old_end = self.cells(self.buf.len());
        self.move_cursor(self.cells(self.cursor), self.cells(0), out);
        self.buf = line;
        self.cursor = 0;
        self.redraw_tail(old_end, out);
        self.move_end(out);
    }

    fn redraw_full(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.prompt.as_bytes());
        out.extend_from_slice(self.buf.as_bytes());
        self.finish_row(out);
        self.move_cursor(self.cells(self.buf.len()), self.cells(self.cursor), out);
    }
}
