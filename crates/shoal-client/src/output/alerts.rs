use shoal_protocol::alerts::Alert;

pub fn shown(alert: &Alert) -> String {
    let attached = (alert.files.iter()).map(|file| format!("Attached file: {}", file.shown()));
    std::iter::once(alert.text())
        .filter(|text| !text.is_empty())
        .chain(attached)
        .collect::<Vec<_>>()
        .join("\n")
}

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
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum AlertListing {
        Alerts(Vec<shoal_protocol::alerts::Alert>),
        Alert(shoal_protocol::alerts::Alert),
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Delivered {
        Sent(shoal_protocol::alerts::Sent),
        Marked(shoal_protocol::chat_marks::ChatMarked),
        Thread(shoal_protocol::threads::Thread),
    }
}

#[cfg(test)]
mod tests;
