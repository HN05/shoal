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

/// A ref as Git names it in short: `main`, `v1.2` or `origin/main`.
pub(crate) fn short_ref(reference: &str) -> &str {
    ["refs/heads/", "refs/tags/", "refs/remotes/"]
        .iter()
        .find_map(|prefix| reference.strip_prefix(prefix))
        .unwrap_or(reference)
}
