//! What the program's output leaves in the viewer's terminal that the viewer must undo or
//! account for: the alternate screen, and cursor position queries the terminal will answer.
use shoal_core::execution::INPUT_MODES_RESET;

const ESC: u8 = 0x1b;
/// A longer control sequence sets no mode Shoal follows.
const SEQUENCE_LIMIT: usize = 64;
/// A soft reset (DECSTR) ends the program's scrolling region, styles, character sets, origin
/// mode and hidden cursor without moving the cursor or clearing anything.
const SOFT_RESET: &str = "\x1b[!p";
const LEAVE_ALTERNATE_SCREEN: &str = "\x1b[?1049l";
const CLEAR_SCREEN: &str = "\x1b[H\x1b[2J";

#[derive(Default)]
pub(super) struct Output {
    state: State,
    sequence: Vec<u8>,
    alternate_screen: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Csi,
    /// OSC, DCS, APC, PM or SOS, whose text is no control sequence.
    String,
}

impl Output {
    /// Follows `bytes` on their way to the terminal. Returns how many cursor position queries
    /// they hold, each of which the terminal answers.
    pub(super) fn scan(&mut self, bytes: &[u8]) -> usize {
        bytes.iter().filter(|&&byte| self.step(byte)).count()
    }

    /// What returns the terminal to the state it had before the view: the primary screen, no
    /// program modes and no input modes such as mouse reporting.
    pub(super) fn leave(&mut self) -> String {
        let mut text = String::new();
        if std::mem::take(&mut self.alternate_screen) {
            text.push_str(LEAVE_ALTERNATE_SCREEN);
        }
        text.push_str(SOFT_RESET);
        text.push_str(INPUT_MODES_RESET);
        text
    }

    /// What draws `screen`, a block's screen as Rex formats it, over whatever the terminal
    /// shows, keeping its scrollback above.
    pub(super) fn repaint(&mut self, screen: &str) -> String {
        let mut text = self.leave();
        text.push_str(CLEAR_SCREEN);
        self.scan(screen.as_bytes());
        text.push_str(screen);
        text
    }

    /// Whether `byte` ends a cursor position query. An escape inside a string ends the string,
    /// whether as its terminator or by starting the next sequence.
    fn step(&mut self, byte: u8) -> bool {
        self.state = match (self.state, byte) {
            (_, ESC) => State::Escape,
            (State::String, 0x07) => State::Ground,
            (State::String, _) => State::String,
            (State::Ground, _) => State::Ground,
            (State::Escape, b'[') => {
                self.sequence.clear();
                State::Csi
            }
            (State::Escape, b']' | b'P' | b'_' | b'^' | b'X') => State::String,
            (State::Escape, _) => State::Ground,
            (State::Csi, 0x40..=0x7e) => {
                self.state = State::Ground;
                return self.finish(byte);
            }
            (State::Csi, _) if self.sequence.len() < SEQUENCE_LIMIT => {
                self.sequence.push(byte);
                State::Csi
            }
            (State::Csi, _) => State::Ground,
        };
        false
    }

    fn finish(&mut self, last: u8) -> bool {
        let sequence = std::mem::take(&mut self.sequence);
        match (sequence.split_first(), last) {
            (Some((b'?', modes)), b'h' | b'l') => {
                let switches = modes
                    .split(|&byte| byte == b';')
                    .any(|mode| matches!(mode, b"47" | b"1047" | b"1049"));
                if switches {
                    self.alternate_screen = last == b'h';
                }
                false
            }
            _ => sequence == b"6" && last == b'n',
        }
    }
}

#[cfg(test)]
mod tests;
