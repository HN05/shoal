//! What the viewer's terminal sends, sorted by whether a person did it. The terminal also
//! answers the queries a program prints, which Rex has answered already, and reports focus and
//! mouse motion that nobody aimed at the program.

/// Ctrl-\, which detaches zmx too.
const DETACH: u8 = 0x1c;
const ESC: u8 = 0x1b;
/// A longer sequence is no key or report, so its bytes pass through as keys.
const SEQUENCE_LIMIT: usize = 256;
const PASTE_END: &[u8] = b"\x1b[201~";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Typed {
    /// Keys, pastes and mouse clicks, which make this viewer the one whose size the block takes.
    Keys(String),
    /// Focus reports, mouse motion and releases. They reach the program only from the viewer
    /// whose size the block takes.
    Reports(String),
    Detach,
}

#[derive(Default)]
pub(super) struct Input {
    pending: Vec<u8>,
    pasting: bool,
    /// Cursor position queries the program printed that this terminal has yet to answer. The
    /// answer looks like Shift-F3, so only an expected one is dropped.
    position_queries: usize,
}

enum Token {
    Keys(usize),
    Report(usize),
    Reply(usize),
    PositionReply(usize),
    Detach,
    PasteStart(usize),
    PasteEnd(usize),
    Incomplete,
}

impl Input {
    pub(super) fn expect_position_reports(&mut self, queries: usize) {
        self.position_queries += queries;
    }

    /// Sorts `bytes` and any held from the last read. Holds an unfinished escape sequence or
    /// character until the next read or [`Self::flush`].
    pub(super) fn feed(&mut self, bytes: &[u8], typed: &mut Vec<Typed>) {
        self.pending.extend_from_slice(bytes);
        let input = std::mem::take(&mut self.pending);
        let mut start = 0;
        while start < input.len() {
            let rest = &input[start..];
            let token = match self.pasting {
                true => pasted(rest),
                false => token(rest),
            };
            let length = match token {
                Token::Incomplete => {
                    self.pending = rest.to_vec();
                    return;
                }
                Token::Detach => {
                    typed.push(Typed::Detach);
                    return;
                }
                token => self.sort(token, rest, typed),
            };
            start += length;
        }
    }

    /// Sends what [`Self::feed`] held as keys, once no more of it arrived: a lone Escape is the
    /// Escape key. An unfinished character, and anything inside a paste, waits for the rest.
    pub(super) fn flush(&mut self, typed: &mut Vec<Typed>) {
        if !self.holds() {
            return;
        }
        let held = std::mem::take(&mut self.pending);
        push(
            typed,
            Typed::Keys(String::from_utf8_lossy(&held).into_owned()),
        );
    }

    /// Whether [`Self::flush`] has bytes to send.
    pub(super) fn holds(&self) -> bool {
        !self.pasting && self.pending.first() == Some(&ESC)
    }

    fn sort(&mut self, token: Token, rest: &[u8], typed: &mut Vec<Typed>) -> usize {
        let (length, kind): (usize, fn(String) -> Typed) = match token {
            Token::Keys(length) => (length, Typed::Keys),
            Token::Report(length) => (length, Typed::Reports),
            Token::PasteStart(length) => {
                self.pasting = true;
                (length, Typed::Keys)
            }
            Token::PasteEnd(length) => {
                self.pasting = false;
                (length, Typed::Keys)
            }
            Token::PositionReply(length) if self.position_queries > 0 => {
                self.position_queries -= 1;
                return length;
            }
            Token::PositionReply(length) => (length, Typed::Keys),
            Token::Reply(length) => return length,
            Token::Detach | Token::Incomplete => unreachable!("handled by feed"),
        };
        let text = String::from_utf8_lossy(&rest[..length]).into_owned();
        push(typed, kind(text));
        length
    }
}

/// Joins `next` to the last piece of the same kind, so one read makes one write.
fn push(typed: &mut Vec<Typed>, next: Typed) {
    match (typed.last_mut(), next) {
        (Some(Typed::Keys(last)), Typed::Keys(next))
        | (Some(Typed::Reports(last)), Typed::Reports(next)) => last.push_str(&next),
        (_, next) => typed.push(next),
    }
}

/// Inside a bracketed paste every byte is text, until the paste ends.
fn pasted(input: &[u8]) -> Token {
    if let Some(end) = find(input, PASTE_END) {
        return Token::PasteEnd(end + PASTE_END.len());
    }
    // Keep a partial end marker, and an unfinished character, for the next read.
    let kept = (1..PASTE_END.len())
        .rev()
        .find(|&length| input.ends_with(&PASTE_END[..length]))
        .unwrap_or(0);
    let text = utf8_prefix(&input[..input.len() - kept]);
    match text {
        0 => Token::Incomplete,
        length => Token::Keys(length),
    }
}

fn token(input: &[u8]) -> Token {
    match input[0] {
        DETACH => Token::Detach,
        ESC => escape(input),
        _ => {
            let plain = input
                .iter()
                .position(|&byte| byte == ESC || byte == DETACH)
                .unwrap_or(input.len());
            match utf8_prefix(&input[..plain]) {
                0 if plain == input.len() => Token::Incomplete,
                // An invalid byte goes on its own and becomes a replacement character.
                0 => Token::Keys(1),
                length => Token::Keys(length),
            }
        }
    }
}

/// The length of the longest prefix of `bytes` that ends on a character boundary, holding back
/// only an unfinished character at the end.
fn utf8_prefix(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(error) => error.valid_up_to() + error.error_len().unwrap_or(1),
    }
}

fn escape(input: &[u8]) -> Token {
    let Some(&kind) = input.get(1) else {
        return Token::Incomplete;
    };
    match kind {
        b'[' => csi(input),
        // OSC, DCS, APC, PM and SOS: only a terminal's answer, never a key.
        b']' | b'P' | b'_' | b'^' | b'X' => string(input),
        b'O' if input.len() < 3 => Token::Incomplete,
        b'O' => Token::Keys(3),
        // Alt and a key.
        _ => Token::Keys(1),
    }
}

/// A string sequence ends with BEL or ST.
fn string(input: &[u8]) -> Token {
    let body = &input[2..];
    let end = body.iter().enumerate().find_map(|(at, &byte)| match byte {
        0x07 => Some(at + 1),
        ESC if body.get(at + 1) == Some(&b'\\') => Some(at + 2),
        _ => None,
    });
    match end {
        Some(end) => Token::Reply(2 + end),
        None if input.len() > SEQUENCE_LIMIT => Token::Keys(2),
        None => Token::Incomplete,
    }
}

fn csi(input: &[u8]) -> Token {
    let Some(final_at) = input
        .iter()
        .skip(2)
        .position(|byte| (0x40..=0x7e).contains(byte))
        .map(|at| at + 2)
    else {
        return match input.len() > SEQUENCE_LIMIT {
            true => Token::Keys(2),
            false => Token::Incomplete,
        };
    };
    let body = &input[2..final_at];
    let length = final_at + 1;
    let parameters = body
        .iter()
        .position(|byte| !(0x30..=0x3f).contains(byte))
        .unwrap_or(body.len());
    let (parameters, intermediates) = body.split_at(parameters);
    let sequence = Csi {
        parameters,
        intermediates,
        last: input[final_at],
    };
    if sequence.is(b'M', b"") {
        return x10_mouse(input);
    }
    sequence.token(length)
}

struct Csi<'a> {
    parameters: &'a [u8],
    intermediates: &'a [u8],
    last: u8,
}

impl Csi<'_> {
    fn is(&self, last: u8, parameters: &[u8]) -> bool {
        self.last == last && self.parameters == parameters && self.intermediates.is_empty()
    }

    fn token(&self, length: usize) -> Token {
        if self.parameters.first() == Some(&b'<') {
            return mouse(self.sgr_mouse(), length);
        }
        if self.is(b'~', b"200") {
            return Token::PasteStart(length);
        }
        if self.detaches() {
            return Token::Detach;
        }
        if self.is(b'I', b"") || self.is(b'O', b"") {
            return Token::Report(length);
        }
        let private = matches!(self.parameters.first(), Some(b'?' | b'>' | b'='));
        // Only answers end in these, or carry `$` as in DECRPM.
        if private || self.intermediates.contains(&b'$') || b"cnt".contains(&self.last) {
            return Token::Reply(length);
        }
        if self.last == b'R' && !self.parameters.is_empty() {
            return Token::PositionReply(length);
        }
        if self.last == b'M' && self.intermediates.is_empty() {
            return mouse(self.urxvt_mouse(), length);
        }
        Token::Keys(length)
    }

    fn numbers(&self) -> impl Iterator<Item = Option<u32>> + '_ {
        self.parameters
            .split(|&byte| byte == b';')
            .map(|field| field.split(|&byte| byte == b':').next().unwrap_or_default())
            .map(|number| std::str::from_utf8(number).ok()?.parse().ok())
    }

    /// Ctrl-\ under the Kitty keyboard protocol or xterm's modifyOtherKeys, ignoring Caps Lock
    /// and Num Lock. A release does not detach again.
    fn detaches(&self) -> bool {
        let ctrl = |modifiers: Option<u32>| {
            modifiers.is_some_and(|value| value.saturating_sub(1) & !(64 | 128) == 4)
        };
        let mut numbers = self.numbers();
        match self.last {
            b'u' if self.intermediates.is_empty() => {
                let released = self
                    .parameters
                    .split(|&byte| byte == b';')
                    .nth(1)
                    .is_some_and(|modifiers| modifiers.ends_with(b":3"));
                numbers.next() == Some(Some(92)) && ctrl(numbers.next().flatten()) && !released
            }
            b'~' => {
                numbers.next() == Some(Some(27))
                    && ctrl(numbers.next().flatten())
                    && numbers.next() == Some(Some(92))
            }
            _ => false,
        }
    }

    fn sgr_mouse(&self) -> Option<Button> {
        let code = std::str::from_utf8(&self.parameters[1..])
            .ok()?
            .split(';')
            .next()?
            .parse()
            .ok()?;
        Some(Button {
            code,
            released: self.last == b'm',
        })
    }

    fn urxvt_mouse(&self) -> Option<Button> {
        let code: u32 = self.numbers().next()??;
        Some(Button {
            code: code.checked_sub(32)?,
            released: false,
        })
    }
}

struct Button {
    code: u32,
    /// SGR reports a release by its final byte.
    released: bool,
}

impl Button {
    /// A press of a button or a wheel turn, as opposed to motion or a release.
    fn pressed(&self) -> bool {
        let motion = self.code & 32 != 0;
        let wheel = self.code & 64 != 0;
        let legacy_release = !wheel && self.code & 3 == 3;
        !(motion || self.released || legacy_release)
    }
}

fn mouse(button: Option<Button>, length: usize) -> Token {
    match button {
        Some(button) if button.pressed() => Token::Keys(length),
        Some(_) => Token::Report(length),
        None => Token::Keys(length),
    }
}

/// `ESC [ M` and three bytes, each offset by 32.
fn x10_mouse(input: &[u8]) -> Token {
    let Some(&code) = input.get(3) else {
        return Token::Incomplete;
    };
    if input.len() < 6 {
        return Token::Incomplete;
    }
    let button = code.checked_sub(32).map(|code| Button {
        code: code.into(),
        released: false,
    });
    mouse(button, 6)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests;
