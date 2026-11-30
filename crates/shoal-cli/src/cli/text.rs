//! Text a command builds before it prints it, so that tests read what it shows.
use std::fmt;

/// Lines written with `write!` and `writeln!`, which need no error handling
/// since they write to memory.
#[derive(Default)]
pub(crate) struct Text(String);

impl Text {
    pub(crate) fn write_fmt(&mut self, arguments: fmt::Arguments<'_>) {
        fmt::Write::write_fmt(&mut self.0, arguments)
            .expect("formatting into a String fails only when a Display impl does");
    }

    pub(crate) fn into_string(self) -> String {
        self.0
    }
}
