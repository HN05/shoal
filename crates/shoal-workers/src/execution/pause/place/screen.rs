use std::io::Write;

use crate::model::Protection;

/// The agent's interface may have left them behind.
const OPEN: &str = "\x1b[?25l\x1b[0m";
/// Leave the alternate screen an agent stopped on it left the terminal on,
/// and show the cursor again. `?1047`, unlike `?1049`, restores no saved
/// cursor position, which on the main screen would move the cursor over
/// the block.
const CLOSE: &str = "\x1b[?1047l\x1b[?25h";
const CLEAR_BELOW: &str = "\x1b[J";
/// Line wrapping stays off while the block draws, so each row the block wraps
/// its lines into takes exactly one terminal row.
const NO_WRAP: &str = "\x1b[?7l";
const WRAP: &str = "\x1b[?7h";
const RULE_WIDTH: usize = 48;
/// Also the least width the block wraps to, beyond which the terminal cuts rows
/// off.
const DEFAULT_WIDTH: usize = 80;
const MIN_WIDTH: usize = 20;

pub(super) struct Screen {
    reason: String,
    resumes_when: String,
    notes: Vec<String>,
    wake: Option<Wake>,
    /// The block's next draw moves up over the rows it took.
    drawn: usize,
}

pub(super) enum Wake {
    Waking,
    Unsent(String),
}

impl Screen {
    pub(super) fn new(protection: &Protection) -> Self {
        Self {
            reason: protection.cause.to_string(),
            resumes_when: protection.wakes().to_string(),
            notes: Vec::new(),
            wake: None,
            drawn: 0,
        }
    }

    /// Keeps its output, and draws the block on a line of its own under it.
    pub(super) fn open(&mut self) {
        let reset = format!("{OPEN}{}\r\n", shoal_core::execution::INPUT_MODES_RESET);
        self.draw(&reset);
    }

    pub(super) fn note(&mut self, line: String) {
        self.notes.push(line);
        self.draw("");
    }

    pub(super) fn wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
        self.draw("");
    }

    /// The terminal may have closed with the session.
    fn draw(&mut self, prefix: &str) {
        let width = shoal_core::execution::terminal_width(std::io::stderr())
            .unwrap_or(DEFAULT_WIDTH)
            .max(MIN_WIDTH);
        let frame = self.frame(width);
        let mut stderr = std::io::stderr().lock();
        let _ = write!(stderr, "{prefix}{frame}");
        let _ = stderr.flush();
    }

    fn frame(&mut self, width: usize) -> String {
        let rows = self.rows(width);
        let up = match self.drawn {
            0 => String::new(),
            drawn => format!("\r\x1b[{drawn}A"),
        };
        self.drawn = rows.len();
        // The terminal's output settings may not turn a newline into a
        // carriage return too.
        let block: String = rows.iter().map(|row| format!("{row}\r\n")).collect();
        format!("{up}{CLEAR_BELOW}{NO_WRAP}{block}{WRAP}")
    }

    fn rows(&self, width: usize) -> Vec<String> {
        let rule = "─".repeat(RULE_WIDTH.min(width));
        let wrapped = self.lines().into_iter().flat_map(|line| wrap(&line, width));
        std::iter::once(rule).chain(wrapped).collect()
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!(" Agent asleep    Wakes when {}", self.resumes_when),
            format!(" Why             {}", self.reason),
        ];
        lines.extend(self.notes.iter().map(|note| format!(" {note}")));
        match &self.wake {
            Some(Wake::Waking) => lines.push(" Waking agent".to_owned()),
            Some(Wake::Unsent(error)) => {
                lines.push(format!(" Cannot ask the daemon to wake the agent: {error}"));
            }
            None => {}
        }
        lines.push(" Enter  Wake now    Ctrl-C  Stop agent".to_owned());
        lines
    }
}

impl Drop for Screen {
    /// Leaves the block in its history.
    fn drop(&mut self) {
        let mut stderr = std::io::stderr().lock();
        let _ = write!(stderr, "{CLOSE}");
        let _ = stderr.flush();
    }
}

/// Each row breaks at the last space that fits, or within a word that does not.
/// Rows after the first are indented as the block's lines are.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut rest: Vec<char> = line.chars().collect();
    while rest.len() > width {
        let row = match rest[1..width].iter().rposition(|c| *c == ' ') {
            Some(space) => {
                let space = space + 1;
                let row: String = rest[..space].iter().collect();
                rest.drain(..=space);
                row
            }
            None => rest.drain(..width).collect(),
        };
        rows.push(row);
        rest.insert(0, ' ');
    }
    rows.push(rest.into_iter().collect());
    rows
}

#[cfg(test)]
mod tests;
