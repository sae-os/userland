//! Host tests for `/bin/sh`'s interactive line editor (`sources/userland/sh/src/line_edit.rs`).

use crate::sh_line_edit::{EditEvent, History, LineEditor};

fn drive(bytes: &[u8], history: &History) -> (EditEvent, Vec<u8>) {
    let mut ed = LineEditor::new(String::from("$ "), 80);
    let mut out = Vec::new();
    for &b in bytes {
        let ev = ed.feed(b, history, &mut out);
        if ev != EditEvent::Continue {
            return (ev, out);
        }
    }
    (EditEvent::Continue, out)
}

#[test]
fn cursor_arrows_midline_edit_home_end_and_delete() {
    let h = History::new();
    // Type "helo", Left twice, insert 'l', End, '!', Enter -> "hello!"
    let (ev, _) = drive(b"helo\x1b[D\x1b[Dl\x1b[4~!\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("hello!")));

    // Type "abcde", Home, Delete ('a'), Right, Ctrl-K -> "b"
    let (ev, _) = drive(b"abcde\x1b[1~\x1b[3~\x1b[C\x0b\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("b")));

    // Ctrl-Left word jump & insert.
    let (ev, _) = drive(b"echo world\x1b[1;5Dhello \r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("echo hello world")));

    // Ctrl-W kills previous word, Ctrl-U kills to start.
    let (ev, _) = drive(b"one two three\x17four\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("one two four")));
    let (ev, _) = drive(b"discard\x15kept\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("kept")));
}

#[test]
fn history_navigation_and_draft_preservation() {
    let mut h = History::new();
    h.push("first");
    h.push("second");

    // Type draft "dr", Up -> "second", Up -> "first", Down -> "second", Down -> "dr", Enter.
    let (ev, _) = drive(b"dr\x1b[A\x1b[A\x1b[B\x1b[B\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("dr")));

    // Up once and submit -> "second".
    let (ev, _) = drive(b"\x1b[A\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("second")));
}

#[test]
fn ctrl_c_ctrl_d_ctrl_l_and_utf8() {
    let h = History::new();
    let (ev, out) = drive(b"partial\x03", &h);
    assert_eq!(ev, EditEvent::Interrupted);
    assert!(out.ends_with(b"^C\n"));

    let (ev, _) = drive(b"\x04", &h);
    assert_eq!(ev, EditEvent::Eof);

    let (ev, out) = drive(b"hi\x0c\r", &h);
    assert_eq!(ev, EditEvent::Submit(String::from("hi")));
    assert!(out.windows(7).any(|w| w == b"\x1b[2J\x1b[H"));

    // UTF-8 backspace erases whole character cleanly.
    let (ev, _) = drive("café\x7fe\r".as_bytes(), &h);
    assert_eq!(ev, EditEvent::Submit(String::from("cafe")));
}

/// A terminal that knows only what the editor may use, with the wait at the
/// right margin that real ones have.
struct Screen {
    columns: usize,
    cells: Vec<Vec<char>>,
    row: usize,
    column: usize,
    wrap: bool,
}

impl Screen {
    fn write(&mut self, bytes: &[u8]) {
        let text: Vec<char> = core::str::from_utf8(bytes).unwrap().chars().collect();
        let mut i = 0;
        while i < text.len() {
            match text[i] {
                '\r' => (self.column, self.wrap) = (0, false),
                '\n' => (self.row, self.column, self.wrap) = (self.row + 1, 0, false),
                '\x08' => (self.column, self.wrap) = (self.column.saturating_sub(1), false),
                '\x1b' => {
                    assert_eq!(text[i + 1], '[');
                    let end = (i + 2..).find(|&k| !text[k].is_ascii_digit()).unwrap();
                    let digits: String = text[i + 2..end].iter().collect();
                    let count = digits.parse().unwrap_or(1);
                    self.wrap = false;
                    let column = self.column;
                    match text[end] {
                        'A' => self.row = self.row.checked_sub(count).expect("above the prompt"),
                        'B' => self.row += count,
                        'C' => self.column = (self.column + count).min(self.columns - 1),
                        'D' => self.column = self.column.saturating_sub(count),
                        'K' => self.line().truncate(column),
                        'J' => {
                            self.line().truncate(column);
                            self.cells.truncate(self.row + 1);
                        }
                        other => panic!("unexpected sequence {other:?}"),
                    }
                    i = end;
                }
                ch => {
                    if self.wrap {
                        (self.row, self.column, self.wrap) = (self.row + 1, 0, false);
                    }
                    let column = self.column;
                    let line = self.line();
                    if line.len() <= column {
                        line.resize(column + 1, ' ');
                    }
                    line[column] = ch;
                    if column + 1 == self.columns {
                        self.wrap = true;
                    } else {
                        self.column += 1;
                    }
                }
            }
            i += 1;
        }
    }

    fn line(&mut self) -> &mut Vec<char> {
        if self.cells.len() <= self.row {
            self.cells.resize(self.row + 1, Vec::new());
        }
        &mut self.cells[self.row]
    }

    /// The text on screen, with rows joined and trailing blanks removed.
    fn text(&self) -> String {
        let mut text = String::new();
        for line in &self.cells {
            let row: String = line.iter().collect();
            text.push_str(&format!("{row:<width$}", width = self.columns));
        }
        String::from(text.trim_end())
    }
}

#[test]
fn wrapped_lines_match_the_screen() {
    let mut history = History::new();
    history.push("a long command that needs several rows on this screen");
    history.push("ls");
    let keys: [&[u8]; 17] = [
        b"x",
        b"yz",
        "\u{e9}".as_bytes(),
        b" ",
        b"word",
        b"\x7f",
        b"\x7f",
        b"\x1b[D",
        b"\x1b[C",
        b"\x01",
        b"\x05",
        b"\x1b[3~",
        b"\x17",
        b"\x1bb",
        b"\x1bf",
        b"\x1b[A",
        b"\x1b[B",
    ];
    for seed in 0..if cfg!(miri) { 2 } else { 400u64 } {
        let columns = 7 + (seed % 9) as usize;
        let mut editor = LineEditor::new(String::from("$ "), columns);
        let mut screen = Screen {
            columns,
            cells: Vec::new(),
            row: 0,
            column: 0,
            wrap: false,
        };
        let mut out = Vec::new();
        editor.start(&mut out);
        let mut random = seed * 7919 + 1;
        for step in 0..120 {
            random = random
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let pick = (random >> 33) as usize;
            let key: &[u8] = match pick % 40 {
                0 => b"\x15",
                1 => b"\x0b",
                other => keys[other % if pick & 1024 == 0 { 5 } else { keys.len() }],
            };
            for &byte in key {
                editor.feed(byte, &history, &mut out);
            }
            screen.write(&out);
            out.clear();
            let line = format!("$ {}", editor.buffer());
            assert_eq!(
                screen.text(),
                line.trim_end(),
                "seed {seed} step {step} key {key:?}"
            );
            let cursor = 2 + editor.cursor_chars();
            assert_eq!(
                (screen.row, screen.column, screen.wrap),
                (cursor / columns, cursor % columns, false),
                "seed {seed} step {step} key {key:?}"
            );
        }
        // Enter starts a row below everything, without an extra blank one.
        let cells = 2 + editor.buffer().chars().count();
        editor.feed(b'\r', &history, &mut out);
        screen.write(&out);
        assert_eq!((screen.row, screen.column), (cells.div_ceil(columns), 0));
    }
}

#[test]
fn a_resize_changes_where_the_line_wraps() {
    let history = History::new();
    // The line fills the old width, then the new one.
    for (old, new) in [(8, 12), (12, 8)] {
        let mut editor = LineEditor::new(String::from("$ "), old);
        let mut screen = Screen {
            columns: new,
            cells: Vec::new(),
            row: 0,
            column: 0,
            wrap: false,
        };
        let mut out = Vec::new();
        editor.start(&mut out);
        editor.resize(new);
        for byte in b"echo a" {
            editor.feed(*byte, &history, &mut out);
        }
        editor.feed(b'\r', &history, &mut out);
        screen.write(&out);
        assert_eq!((screen.row, screen.column), (1, 0), "{old} to {new}");
        assert_eq!(screen.text(), "$ echo a");
    }
}
