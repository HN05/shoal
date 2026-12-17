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
        Alerts(crate::output::Listing<Vec<Alert>>),
        Alert(crate::output::Listing<Alert>),
    }
}

impl From<Alert> for AlertListing {
    fn from(alert: Alert) -> Self {
        Self::Alert(crate::output::Listing::Ordinary(alert))
    }
}

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Delivered {
        Sent(shoal_protocol::alerts::Sent),
        Marked(shoal_protocol::chat_marks::ChatMarked),
        Thread(shoal_protocol::threads::Thread),
        Item(crate::forge::items::item::Item),
    }
}

#[cfg(test)]
mod tests;
