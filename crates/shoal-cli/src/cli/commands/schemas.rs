//! `view --schema`: what a path names and what may follow it.
use anyhow::{Result, bail};
use shoal_protocol::threads::ThreadNumber;
use shoal_selectors::{
    Current, Described, Entities, Kind, Members, Narrowing, Path, PropertySchema, Query, Schema,
    SectionSchema, StepSchema,
};

use crate::cli::{
    args::items::{ItemWord, MorePaths, ViewArgs},
    completion::commands_taking,
    context::CommandContext,
    leaf::{Effect, effect_of},
    output::{Palette, Style},
    ui,
};
use crate::client::output::schemas::{PathCommand, PathSchema, PathSchemas};

pub(super) async fn show(
    ctx: &CommandContext<ViewArgs>,
    item: Option<ItemWord>,
    more: Vec<MorePaths>,
) -> Result<i32> {
    let mut schemas = match named(item)? {
        Named::Paths(paths) => described(ctx, paths).await?,
        Named::Entity {
            text,
            kind,
            argument,
        } => vec![with_commands(Schema::of_entity(text, kind), &argument)],
    };
    let more = more.into_iter().flat_map(|more| more.0).collect();
    schemas.extend(described(ctx, more).await?);
    ctx.show(PathSchemas { schemas }, |shown| {
        for line in lines(shown, Palette::stdout(ctx.json)) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

/// What an item argument names, which spells some paths its own way.
enum Named {
    Paths(Vec<Path>),
    /// One entity named by `text`, which is no path, with what the commands
    /// that take it read as their argument.
    Entity {
        text: String,
        kind: Kind,
        argument: String,
    },
}

fn named(item: Option<ItemWord>) -> Result<Named> {
    let one = |selector| Path {
        entities: Entities::Query(Query::One(selector)),
        member: None,
    };
    let spelt = |text: &str| Path::parse_all(text).map(Named::Paths);
    Ok(match item {
        None => {
            let kinds: Vec<String> = (Kind::ALL.into_iter())
                .filter(|kind| kind.forms_sets())
                .map(|kind| format!("{} ({})", kind.prefix(), kind.noun()))
                .collect();
            bail!(
                "name a path to describe, such as m or s12/files; the kinds are {}",
                kinds.join(", ")
            )
        }
        Some(ItemWord::Labels(_)) => bail!("labels are no path; describe what holds them instead"),
        Some(ItemWord::Watches) => bail!("watches are no path; describe what they watch instead"),
        Some(ItemWord::Paths(paths)) => Named::Paths(paths),
        Some(ItemWord::Current(current)) => Named::Paths(vec![Path {
            entities: Entities::Current(current),
            member: None,
        }]),
        Some(ItemWord::Kind(kind)) => spelt(kind.selector_kind().prefix())?,
        Some(ItemWord::Thread(ThreadNumber::Own(number))) => spelt(&format!("t{number}"))?,
        Some(ItemWord::Thread(number)) => spelt(&number.to_string())?,
        Some(ItemWord::Review(Some(selector))) => Named::Paths(vec![one(selector)]),
        Some(ItemWord::Review(None)) => Named::Entity {
            text: Kind::Review.prefix().to_owned(),
            kind: Kind::Review,
            argument: "s1/review1".to_owned(),
        },
        Some(ItemWord::Item(item)) => match (item.selector(), item.input) {
            (Some(selector), _) => Named::Paths(vec![one(selector)]),
            (None, input) => Named::Entity {
                text: input.to_string(),
                kind: item.kind.selector_kind(),
                argument: input.to_string(),
            },
        },
    })
}

/// The schema of each of `paths`. Only `.` asks the daemon, for the kind of
/// the current entity.
async fn described(ctx: &CommandContext<ViewArgs>, paths: Vec<Path>) -> Result<Vec<PathSchema>> {
    let mut schemas = Vec::with_capacity(paths.len());
    for path in paths {
        let kind = match path.kind() {
            Some(kind) => kind,
            None => ui::current_selector(ctx, Current::Innermost).await?.kind(),
        };
        path.check(kind)?;
        let text = path.to_string();
        schemas.push(with_commands(Schema::of(&path, kind), &text));
    }
    Ok(schemas)
}

/// `schema` with the commands that take `text`.
fn with_commands(schema: Schema, text: &str) -> PathSchema {
    let (set, member) = match &schema.names {
        Described::Entity { .. } => (false, false),
        Described::Set { .. } => (true, false),
        Described::Property(_)
        | Described::Section(_)
        | Described::Entry { .. }
        | Described::LeaseValue { .. } => (false, true),
    };
    let commands = (commands_taking(text, schema.kind, set, member).into_iter())
        .filter_map(|path| {
            Some(PathCommand {
                effect: effect_of(&path)?,
                command: path.join(" "),
            })
        })
        .collect();
    PathSchema { schema, commands }
}

fn lines(shown: &PathSchemas, palette: Palette) -> Vec<String> {
    let mut lines = Vec::new();
    for schema in &shown.schemas {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(schema_lines(schema, palette));
    }
    lines
}

fn schema_lines(shown: &PathSchema, palette: Palette) -> Vec<String> {
    let Schema { path, kind, names } = &shown.schema;
    let what = match names {
        Described::Entity { .. } => kind.noun().to_owned(),
        Described::Set { .. } => format!("set of {}", super::overview::plural(*kind)),
        Described::Property(property) => {
            format!("{} property, {}", kind.noun(), property.value.noun())
        }
        Described::Section(_) => format!("{} section", kind.noun()),
        Described::Entry { section, .. } => format!("entry of {} section {section}", kind.noun()),
        Described::LeaseValue { kind: lease, .. } => {
            format!("value of a lease in {} section {lease}", kind.noun())
        }
    };
    let mut sections: Vec<(&str, Vec<(String, String)>)> = Vec::new();
    match names {
        Described::Entity {
            members,
            narrowing,
            items,
        } => {
            sections.extend(member_rows(members));
            sections.push(("Filters", narrowing_rows(narrowing, None)));
            sections.push(("Items", items.iter().map(item_row).collect()));
        }
        Described::Set {
            members,
            narrowing,
            default,
        } => {
            sections.extend(member_rows(members));
            sections.push(("Filters", narrowing_rows(narrowing, default.as_deref())));
        }
        Described::Property(property) => {
            sections.push(("Comparison", comparison_rows(property)));
        }
        Described::Section(section) => {
            let entry = section.entry.iter();
            let rows = entry.map(|entry| (entry.clone(), "one entry".to_owned()));
            sections.push(("Entries", rows.collect()));
        }
        Described::Entry { values, .. } => {
            let rows = values.iter().map(|value| (value.clone(), String::new()));
            sections.push(("Values", rows.collect()));
        }
        Described::LeaseValue { .. } => {}
    }
    let commands = shown.commands.iter().map(|command| {
        let effect = match command.effect {
            Effect::Read => "read",
            Effect::Action => "action",
        };
        (format!("shoal {}", command.command), effect.to_owned())
    });
    sections.push((
        "Supported commands (permission is checked when one runs)",
        commands.collect(),
    ));
    let mut lines = vec![format!("{path}  {what}")];
    for (heading, rows) in sections {
        if rows.is_empty() {
            continue;
        }
        lines.push(palette.paint(Style::Heading, heading));
        let widths = rows.iter().map(|(name, _)| shoal_text::width(name));
        let width = widths.max().unwrap_or(0);
        lines.extend(rows.iter().map(|(name, text)| {
            let line = format!("  {}  {text}", shoal_text::pad(name, width));
            line.trim_end().to_owned()
        }));
    }
    lines
}

fn member_rows(members: &Members) -> [(&'static str, Vec<(String, String)>); 3] {
    let property = |property: &PropertySchema| {
        let text = match &property.condition {
            Some(condition) => format!("{:<9}  '{condition}'", property.value.noun()),
            None => property.value.noun().to_owned(),
        };
        (property.path.clone(), text)
    };
    let section = |section: &SectionSchema| {
        let entry = section.entry.as_ref();
        let text = entry.map(|entry| format!("one entry: {}{entry}", section.path));
        (section.path.clone(), text.unwrap_or_default())
    };
    [
        (
            "Properties",
            members.properties.iter().map(property).collect(),
        ),
        ("Sections", members.sections.iter().map(section).collect()),
        ("Steps", members.steps.iter().map(set_row).collect()),
    ]
}

fn set_row(step: &StepSchema) -> (String, String) {
    (step.path.clone(), super::overview::plural(step.kind))
}

fn item_row(item: &StepSchema) -> (String, String) {
    (item.path.clone(), item.kind.noun().to_owned())
}

fn narrowing_rows(narrowing: &Narrowing, default: Option<&str>) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = (narrowing.filters.iter())
        .map(|filter| (filter.clone(), String::new()))
        .collect();
    if let Some(default) = default {
        rows.push(("default".to_owned(), default.to_owned()));
    }
    if let Some(condition) = &narrowing.condition {
        rows.push(("condition".to_owned(), format!("'{condition}'")));
    }
    rows
}

fn comparison_rows(property: &PropertySchema) -> Vec<(String, String)> {
    let symbols: Vec<&str> = property.operators.iter().map(|op| op.symbol()).collect();
    let mut rows = vec![("operators".to_owned(), symbols.join(" "))];
    if !property.units.is_empty() {
        rows.push(("units".to_owned(), property.units.join(", ")));
    }
    if let Some(condition) = &property.condition {
        rows.push(("condition".to_owned(), format!("'{condition}'")));
    }
    rows
}

#[cfg(test)]
mod tests;
