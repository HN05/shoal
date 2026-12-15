use std::ops::Range;

use toml::de::{DeTable, DeValue, Error};

pub(crate) fn setting_at(text: &str, error: &Error) -> Option<Vec<String>> {
    let span = error.span()?;
    let root = DeTable::parse(text).ok()?;
    path_at(root.get_ref(), &span)
}

fn path_at(table: &DeTable<'_>, span: &Range<usize>) -> Option<Vec<String>> {
    let covers = |range: Range<usize>| range.start <= span.start && range.end >= span.end;
    if let Some((key, _)) = table.iter().find(|(key, _)| covers(key.span())) {
        return Some(vec![key.get_ref().to_string()]);
    }
    for (key, value) in table.iter() {
        if let DeValue::Table(table) = value.get_ref()
            && let Some(inner) = path_at(table, span)
        {
            return Some(
                std::iter::once(key.get_ref().to_string())
                    .chain(inner)
                    .collect(),
            );
        }
    }
    table
        .iter()
        .find(|(_, value)| covers(value.span()))
        .map(|(key, _)| vec![key.get_ref().to_string()])
}
