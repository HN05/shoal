use shoal_protocol::entities::Entity;
use shoal_selectors::{Member, Path, Property, Selector, Value};

use crate::cli::output::{Palette, Style};
use crate::cli::status_lines;
use crate::client::output::view::EntityView;

/// The properties `paths` name, each once, in the order they name them.
pub(super) fn properties(paths: &[Path]) -> Vec<Property> {
    let mut properties = Vec::new();
    for path in paths {
        if let Some(Member::Property(property)) = path.member
            && !properties.contains(&property)
        {
            properties.push(property);
        }
    }
    properties
}

/// A header of `properties`, then a row per entity with its value of
/// each; nothing without entities.
pub(super) fn lines(
    views: &[EntityView],
    properties: &[Property],
    palette: Palette,
) -> Vec<String> {
    if views.is_empty() {
        return Vec::new();
    }
    let header: Vec<String> = std::iter::once(String::new())
        .chain(properties.iter().map(|property| property.path()))
        .collect();
    let cells: Vec<Vec<String>> = std::iter::once(header)
        .chain(views.iter().map(|view| cells(view, properties)))
        .collect();
    let widths: Vec<usize> = (0..=properties.len())
        .map(|column| {
            let widths = cells.iter().filter_map(|row| row.get(column));
            widths
                .map(|cell| shoal_text::width(cell))
                .max()
                .unwrap_or(0)
        })
        .collect();
    let of_rows = std::iter::once(None).chain(views.iter().map(Some));
    (cells.iter().zip(of_rows))
        .map(|(row, of)| {
            let error = (of.and_then(|of| of.error.as_ref()))
                .map(|error| palette.paint(Style::Warning, error).to_string());
            if let (Some(error), Some([])) = (&error, of.map(|of| of.fields.as_slice())) {
                return format!("{}  {error}", row[0]);
            }
            let padded: Vec<String> = (row.iter().zip(&widths))
                .map(|(cell, width)| shoal_text::pad(cell, *width))
                .chain(error)
                .collect();
            padded.join("  ").trim_end().to_owned()
        })
        .collect()
}

fn cells(view: &EntityView, properties: &[Property]) -> Vec<String> {
    let value = |property: &Property| {
        let field = view.fields.iter().find(|field| field.property == *property);
        shown(field.and_then(|field| field.value.as_ref()))
    };
    std::iter::once(label(view))
        .chain(properties.iter().map(value))
        .collect()
}

/// What names the entity in text, by its URL where it has no selector.
pub(super) fn label(view: &EntityView) -> String {
    name(view.selector, &view.entity)
}

pub(super) fn name(selector: Option<Selector>, entity: &Entity) -> String {
    match (selector, entity) {
        (Some(selector), Entity::Machine { name, .. } | Entity::Repository { name, .. }) => {
            status_lines::label(selector, Some(name))
        }
        (Some(selector), _) => selector.to_string(),
        (None, Entity::Item { url }) => url.to_string(),
        (None, _) => String::new(),
    }
}

pub(super) fn shown(value: Option<&Value>) -> String {
    match value {
        None => "-".to_owned(),
        Some(Value::Text(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bytes(bytes)) => shoal_protocol::queue::holds::size_label(*bytes),
        Some(Value::Bool(true)) => "yes".to_owned(),
        Some(Value::Bool(false)) => "no".to_owned(),
    }
}

#[cfg(test)]
mod tests;
