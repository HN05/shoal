use std::fmt;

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
