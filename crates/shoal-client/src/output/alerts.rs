//! How an alert reads where agents and the user see it: in a hook's
//! context, a list or a picker's preview.
use shoal_protocol::alerts::Alert;

/// The alert's text, after the space that sent it or that it is about,
/// followed by a line for each file attached to it.
pub fn shown(alert: &Alert) -> String {
    let attached = (alert.files.iter()).map(|file| format!("Attached file: {}", file.shown()));
    std::iter::once(alert.text())
        .filter(|text| !text.is_empty())
        .chain(attached)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `text` with its later lines indented by `indent`, so a multi-line alert
/// reads as one entry of a list.
pub fn hanging_indent(text: &str, indent: &str) -> String {
    text.lines()
        .enumerate()
        .map(|(n, line)| {
            if n == 0 || line.is_empty() {
                line.to_owned()
            } else {
                format!("{indent}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

crate::output::one_of! {
    /// What `shoal alert list` prints: the alerts it lists, or each alert as it
    /// follows them.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum AlertListing {
        Alerts(Vec<shoal_protocol::alerts::Alert>),
        Alert(shoal_protocol::alerts::Alert),
    }
}

crate::output::one_of! {
    /// What `shoal send` prints: the alert it sent, the final message it marks
    /// to send, or the thread it posted in.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Delivered {
        Sent(shoal_protocol::alerts::Sent),
        Marked(shoal_protocol::chat_marks::ChatMarked),
        Thread(shoal_protocol::threads::Thread),
    }
}

#[cfg(test)]
mod tests;
