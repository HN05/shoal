#[derive(Default)]
pub(super) struct Clipboard {
    focus: Focus,
    paste: bool,
    input: Escape,
    mode: Escape,
    write: Osc52,
}

#[derive(Default, PartialEq)]
enum Focus {
    #[default]
    Disabled,
    Foreground,
    Background,
}

impl Clipboard {
    pub(super) fn input(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            match self.input.push(byte) {
                b"\x1b[200~" => self.paste = true,
                b"\x1b[201~" => self.paste = false,
                b"\x1b[O" if !self.paste && self.focus != Focus::Disabled => {
                    self.focus = Focus::Background;
                }
                b"\x1b[I" if !self.paste && self.focus != Focus::Disabled => {
                    self.focus = Focus::Foreground;
                }
                _ => {}
            }
        }
    }

    pub(super) fn screen(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        if self.focus != Focus::Background && matches!(self.write, Osc52::Idle) {
            for &byte in &bytes {
                self.mode_change(byte);
            }
            return bytes;
        }
        let mut shown = Vec::with_capacity(bytes.len());
        for byte in bytes {
            self.mode_change(byte);
            self.write
                .forward(byte, self.focus == Focus::Background, &mut shown);
        }
        shown
    }

    fn mode_change(&mut self, byte: u8) {
        match self.mode.push(byte) {
            b"\x1b[?1004h" if self.focus == Focus::Disabled => self.focus = Focus::Foreground,
            b"\x1b[?1004l" | b"\x1bc" => self.focus = Focus::Disabled,
            _ => {}
        }
    }
}

#[derive(Default)]
struct Escape {
    bytes: [u8; 8],
    len: usize,
}

impl Escape {
    fn push(&mut self, byte: u8) -> &[u8] {
        if byte == 0x1b {
            self.len = 0;
        } else if self.len == 0 || self.len == self.bytes.len() {
            return &[];
        }
        self.bytes[self.len] = byte;
        self.len += 1;
        &self.bytes[..self.len]
    }
}

const CLIPBOARD: &[u8] = b"\x1b]52;c;";
const DEFAULT_SELECTION: &[u8] = b"\x1b]52;;";

#[derive(Default)]
enum Osc52 {
    #[default]
    Idle,
    Prefix(&'static [u8]),
    Payload,
    Terminator,
}

impl Osc52 {
    fn forward(&mut self, byte: u8, background: bool, shown: &mut Vec<u8>) {
        *self = match *self {
            Self::Idle => Self::start(byte, background, shown),
            Self::Prefix(CLIPBOARD | DEFAULT_SELECTION) if byte != b'?' => {
                Self::payload(byte, shown)
            }
            Self::Prefix(prefix) => Self::header(prefix, byte, background, shown),
            Self::Payload => Self::payload(byte, shown),
            Self::Terminator if byte == b'\\' => Self::Idle,
            Self::Terminator => Self::header(b"\x1b", byte, background, shown),
        };
    }

    fn start(byte: u8, background: bool, shown: &mut Vec<u8>) -> Self {
        if byte == 0x1b && background {
            Self::Prefix(b"\x1b")
        } else {
            shown.push(byte);
            Self::Idle
        }
    }

    fn header(prefix: &[u8], byte: u8, background: bool, shown: &mut Vec<u8>) -> Self {
        for header in [CLIPBOARD, DEFAULT_SELECTION] {
            if header.starts_with(prefix) && header.get(prefix.len()) == Some(&byte) {
                return Self::Prefix(&header[..=prefix.len()]);
            }
        }
        shown.extend_from_slice(prefix);
        Self::start(byte, background, shown)
    }

    fn payload(byte: u8, shown: &mut Vec<u8>) -> Self {
        match byte {
            0x07 => Self::Idle,
            0x1b => Self::Terminator,
            b'+' | b'/' | b'=' | b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => Self::Payload,
            _ => {
                shown.push(byte);
                Self::Idle
            }
        }
    }
}

#[cfg(test)]
mod tests;
