pub(crate) struct DraftMarker {
    pub prefixes: &'static [&'static str],
    pub marker: &'static str,
}

impl DraftMarker {
    pub fn prefix_len(&self, title: &str) -> Option<usize> {
        self.prefixes.iter().find_map(|prefix| {
            title
                .get(..prefix.len())
                .filter(|start| start.eq_ignore_ascii_case(prefix))
                .map(|_| prefix.len())
        })
    }

    pub fn draft_title(&self, title: &str, draft: bool) -> String {
        let bare = self
            .prefix_len(title)
            .map_or(title, |len| title[len..].trim_start());
        if draft {
            format!("{} {bare}", self.marker)
        } else {
            bare.to_owned()
        }
    }
}

#[cfg(test)]
mod tests;
