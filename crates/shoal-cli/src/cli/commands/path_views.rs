use anyhow::{Result, bail};
use shoal_protocol::entities::Page;
use shoal_protocol::field_rows::{FieldRow, FieldRows};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::{Entities, Member, Path, Property, Query, Selector, Value};

use super::overview;
use crate::cli::{
    args::PageArgs,
    args::items::ViewArgs,
    args::space_arg::SpaceArg,
    context::CommandContext,
    output::{Palette, Style},
    ui,
};

/// What `view` shows of `paths`: the properties they name of each entity
/// they reach, the status line of each entity they name, or one entity's
/// overview or section.
pub(super) async fn show(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    space: Option<SpaceArg>,
    repository: Option<String>,
    page: overview::Page,
) -> Result<i32> {
    let shape = Shape::of(&paths)?;
    if let (Shape::Entity | Shape::Section, [path]) = (shape, paths.as_slice()) {
        return overview::show(ctx, path.clone(), space, repository, page).await;
    }
    let context = match space {
        Some(space) => Some(ui::space_of(ctx, space).await?),
        None => ui::space_here(ctx).await?,
    };
    let mut resolved = Vec::with_capacity(paths.len());
    for path in paths {
        resolved.push(without_current(ctx, path).await?);
    }
    let page = Page {
        limit: Some(page.limit.unwrap_or(PageArgs::LIMIT)),
        after: page.after.as_deref().map(Selector::parse).transpose()?,
    };
    match shape {
        Shape::Fields => fields(ctx, resolved, context, page).await,
        _ => lines(ctx, resolved, context, page).await,
    }
}

/// How `view` lays out what its paths name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// A row of each entity's properties.
    Fields,
    /// A status line per entity of a set.
    Lines,
    /// One entity, whose overview shows alone and whose status line shows
    /// beside others.
    Entity,
    /// A section of one entity, or one entry of it.
    Section,
}

impl Shape {
    fn of(paths: &[Path]) -> Result<Self> {
        let shapes = paths.iter().map(Self::of_one).collect::<Result<Vec<_>>>()?;
        let all = |shape: Self| shapes.iter().all(|each| *each == shape);
        let lines = |shape: &Self| matches!(shape, Self::Lines | Self::Entity);
        let named = || {
            let named: Vec<String> = paths.iter().map(ToString::to_string).collect();
            named.join(", ")
        };
        Ok(match shapes.as_slice() {
            [one] => *one,
            _ if all(Self::Fields) => Self::Fields,
            _ if shapes.iter().all(lines) => Self::Lines,
            _ if all(Self::Section) => bail!(
                "view shows one section at a time, so view {} apart",
                named()
            ),
            _ => bail!(
                "view shows the properties of entities, the status lines of entities, or one entity's section; {} mix them, so view them apart",
                named()
            ),
        })
    }

    fn of_one(path: &Path) -> Result<Self> {
        Ok(match (&path.entities, &path.member) {
            (_, Some(Member::Property(_))) => Self::Fields,
            (Entities::Query(Query::Set(_)), None) => Self::Lines,
            (Entities::Query(Query::Set(set)), Some(member)) => bail!(
                "`{path}` names a section of each member of a set, which view shows of one entity at a time, as in {}1/{member}",
                set.kind().prefix()
            ),
            (_, None) => Self::Entity,
            (_, Some(_)) => Self::Section,
        })
    }
}

/// `path` with its current entity resolved where the command runs.
async fn without_current(ctx: &CommandContext<ViewArgs>, path: Path) -> Result<Path> {
    let Entities::Current(current) = path.entities else {
        return Ok(path);
    };
    let selector = ui::current_selector(ctx, current).await?;
    let path = Path {
        entities: Entities::Query(Query::One(selector)),
        ..path
    };
    path.check(selector.kind())?;
    Ok(path)
}

async fn fields(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    context: Option<SpaceSelector>,
    page: Page,
) -> Result<i32> {
    let properties = named_properties(&paths);
    let rows = crate::client::spaces::field_rows(&ctx.paths, paths, context, page).await?;
    warn(ctx, &rows.partial);
    let failed = rows.rows.iter().any(|row| row.error.is_some());
    ctx.show(rows, |rows| {
        for line in field_lines(rows, &properties, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(i32::from(failed))
}

async fn lines(
    ctx: &CommandContext<ViewArgs>,
    paths: Vec<Path>,
    context: Option<SpaceSelector>,
    page: Page,
) -> Result<i32> {
    let queries = (paths.into_iter())
        .filter_map(|path| match path.entities {
            Entities::Query(query) => Some(query),
            Entities::Current(_) => None,
        })
        .collect();
    let lines = crate::client::spaces::status_lines(&ctx.paths, queries, context, page).await?;
    warn(ctx, &lines.partial);
    ctx.show(lines, |lines| {
        for line in crate::cli::status_lines::render(lines, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

fn warn(ctx: &CommandContext<ViewArgs>, partial: &[String]) {
    if !ctx.json {
        for note in partial {
            eprintln!("warning: {note}");
        }
    }
}

/// The properties `paths` name, each once, in the order they name them.
fn named_properties(paths: &[Path]) -> Vec<Property> {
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
/// each, then how many the page shows of all.
fn field_lines(rows: &FieldRows, properties: &[Property], palette: Palette) -> Vec<String> {
    let header: Vec<String> = std::iter::once(String::new())
        .chain(properties.iter().map(|property| property.path()))
        .collect();
    let cells: Vec<Vec<String>> = std::iter::once(header)
        .chain(rows.rows.iter().map(|row| cells(row, properties)))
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
    let of_rows = std::iter::once(None).chain(rows.rows.iter().map(Some));
    let mut lines: Vec<String> = (cells.iter().zip(of_rows))
        .map(|(row, of)| match of.and_then(|of| of.error.as_ref()) {
            Some(error) => format!("{}  {}", row[0], palette.paint(Style::Warning, error)),
            None => {
                let padded: Vec<String> = (row.iter().zip(&widths))
                    .map(|(cell, width)| shoal_text::pad(cell, *width))
                    .collect();
                padded.join("  ").trim_end().to_owned()
            }
        })
        .collect();
    if rows.rows.is_empty() {
        lines.clear();
    }
    if let Some(next) = rows.next {
        lines.push(format!(
            "{} of {} shown; more with --after {next}",
            rows.rows.len(),
            rows.total
        ));
    }
    lines
}

fn cells(row: &FieldRow, properties: &[Property]) -> Vec<String> {
    let value = |property: &Property| {
        let field = row.fields.iter().find(|field| field.property == *property);
        match field.and_then(|field| field.value.as_ref()) {
            Some(value) => shown(value),
            None => "-".to_owned(),
        }
    };
    std::iter::once(row.selector.to_string())
        .chain(properties.iter().map(value))
        .collect()
}

fn shown(value: &Value) -> String {
    match value {
        Value::Text(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bytes(bytes) => shoal_protocol::queue::holds::size_label(*bytes),
        Value::Bool(true) => "yes".to_owned(),
        Value::Bool(false) => "no".to_owned(),
    }
}

#[cfg(test)]
mod tests;
