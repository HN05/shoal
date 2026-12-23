use anyhow::{Result, bail};
use shoal_protocol::sections::{Content, Overview, RelationSummary, SectionSummary, Summary};
use shoal_protocol::time::UnixTime;
use shoal_selectors::{Entities, Kind, Member, Path, Query, Section, Selector};

use crate::cli::{
    args::items::ViewArgs,
    args::space_arg::SpaceArg,
    context::CommandContext,
    output::{Palette, Style},
    ui,
};

mod fields;
mod sections;
pub(super) mod sessions;

/// Which part of a long section to show.
pub(super) struct Page {
    pub limit: Option<u32>,
    pub after: Option<String>,
}

/// The overview of the one entity `path` names, or one of its sections or
/// a section's entry, where an item without its owner is in the
/// repository `repository` names, else takes the one of the space `space`.
pub(super) async fn show(
    ctx: &CommandContext<ViewArgs>,
    path: Path,
    space: Option<SpaceArg>,
    repository: Option<String>,
    page: Page,
) -> Result<i32> {
    let mut selector = match path.entities {
        Entities::Query(Query::One(selector)) => selector,
        Entities::Current(current) => ui::current_selector(ctx, current).await?,
        Entities::Query(Query::Set(set)) => bail!("{set} names a set, which has no overview"),
    };
    path.check(selector.kind())?;
    let context = match space {
        Some(space) => Some(ui::space_of(ctx, space).await?),
        None => ui::space_here(ctx).await?,
    };
    // The user's terminal has no space, so its directory names the
    // repository of a bare item.
    if context.is_none() && repository.is_none() {
        selector = ui::in_current_repository(ctx, selector).await?;
    }
    let repository = match repository {
        Some(value) => Some(ui::named_repository(ctx, value).await?),
        None => None,
    };
    let palette = Palette::stdout(ctx.json);
    let (section, entry) = match path.member {
        None => (None, None),
        Some(Member::Section(section)) => (Some(section), None),
        Some(Member::Entry { section, name }) => (Some(section), Some(name)),
        Some(Member::Property(property)) => {
            bail!("{property} is a property, which `view` shows as a field")
        }
    };
    let part = crate::client::overviews::SectionPart {
        entry,
        limit: page.limit,
        after: page.after,
    };
    match section {
        None => {
            let overview =
                crate::client::overviews::overview(&ctx.paths, selector, context, repository);
            let overview = overview.await?;
            if !ctx.json {
                for note in &overview.partial {
                    eprintln!("warning: {note}");
                }
            }
            ctx.show(overview, |overview| {
                for line in overview_lines(overview, palette, UnixTime::now()) {
                    outln!("{line}");
                }
            })?;
        }
        Some(Section::Sessions) if let Selector::Space(number) = selector => {
            let content = crate::client::overviews::section(
                &ctx.paths,
                selector,
                Section::Sessions,
                context,
                repository,
                part,
            );
            let Content::Sessions(agent) = content.await? else {
                bail!("the daemon answered a session section with another section");
            };
            let view = sessions::view(ctx, number, *agent).await?;
            ctx.show(view, |view| {
                for line in sessions::lines(view, number, palette, UnixTime::now()) {
                    outln!("{line}");
                }
            })?;
        }
        Some(section) => {
            let content = crate::client::overviews::section(
                &ctx.paths, selector, section, context, repository, part,
            );
            ctx.show(content.await?, |content| {
                for line in sections::lines(content, palette) {
                    outln!("{line}");
                }
            })?;
        }
    }
    Ok(0)
}

/// The overview of the space `id` names, as a picker previews it. A space
/// another machine runs, or one gone since the picker listed it, says why.
pub(super) async fn preview(ctx: &crate::cli::context::Context, id: &str) -> Result<i32> {
    let space = shoal_protocol::space_names::SpaceSelector::id(&id.to_owned().into());
    let palette = Palette::picker();
    let shown = async {
        let located = crate::client::spaces::locate(&ctx.paths, space).await?;
        let selector = shoal_selectors::Selector::Space(located.number());
        crate::client::overviews::overview(&ctx.paths, selector, None, None).await
    };
    match shown.await {
        Ok(overview) => {
            for line in overview_lines(&overview, palette, UnixTime::now()) {
                outln!("{line}");
            }
        }
        Err(error) => outln!("{}", palette.paint(Style::Warning, format!("{error:#}"))),
    }
    Ok(0)
}

/// The entity's status line, then a line per field a space records, and
/// a line per relation and per section, each starting with the relative
/// selector that shows more, then a line per failure that kept several
/// sections unread.
fn overview_lines(overview: &Overview, palette: Palette, now: UnixTime) -> Vec<String> {
    let mut rows = (overview.fields.as_deref())
        .map(|own| fields::rows(own, palette, now))
        .unwrap_or_default();
    rows.extend((overview.relations.iter()).map(|relation| {
        (
            format!("/{}", relation.step.prefix()),
            relation_text(relation),
        )
    }));
    rows.extend((overview.sections.iter()).map(|summary| {
        (
            format!("/{}", summary.section),
            summary_text(summary, palette),
        )
    }));
    let width = rows
        .iter()
        .map(|(selector, _)| selector.len())
        .max()
        .unwrap_or(0);
    let mut lines = vec![crate::cli::status_lines::line(&overview.line, palette)];
    lines.extend((rows.into_iter()).map(|(selector, text)| {
        format!("  {selector:<width$}  {text}")
            .trim_end()
            .to_owned()
    }));
    lines.extend((overview.unread.iter()).map(|unread| {
        let sections = counted(unread.sections.len(), "section", "sections");
        let text = format!("{sections} not read: {}", unread.error);
        format!("  {}", palette.paint(Style::Warning, text))
    }));
    lines
}

fn relation_text(relation: &RelationSummary) -> String {
    let counted = counted(relation.total, relation.step.noun(), &plural(relation.step));
    match relation.noted {
        0 => counted,
        noted => format!("{counted}, {noted} {}", attention(relation.step)),
    }
}

/// What the members a relation notes need, by their kind.
fn attention(kind: Kind) -> &'static str {
    match kind {
        Kind::Space => "blocked or waiting",
        Kind::Thread => "waiting",
        Kind::Alert => "unread",
        Kind::Machine => "offline",
        Kind::Repository | Kind::Issue | Kind::Pr | Kind::Ci | Kind::Approval => "noted",
        Kind::Post | Kind::Review => "noted",
    }
}

fn summary_text(summary: &SectionSummary, palette: Palette) -> String {
    match &summary.summary {
        Summary::Count { count, noted } => count_text(summary.section, *count, *noted),
        Summary::Text { text } => text.clone(),
        Summary::Latest { entry } => super::log::entry_line(entry, palette),
        Summary::Unread { error, .. } => {
            palette.paint(Style::Warning, format!("not read: {error}"))
        }
    }
}

/// A section's count in its own words, with what its noted items are.
fn count_text(section: Section, count: usize, noted: usize) -> String {
    let (one, many, noted_as) = match section {
        Section::Blockers => ("blocker", "blockers", ""),
        Section::Conflicts => (
            "file changed on both sides",
            "files changed on both sides",
            "conflicting",
        ),
        Section::Edits => ("edit", "edits", "mixed"),
        Section::Checkpoints => ("checkpoint", "checkpoints", ""),
        Section::Files => ("attached file", "attached files", ""),
        Section::Leases => ("lease", "leases", ""),
        Section::Sessions => ("session", "sessions", ""),
        Section::Usage => ("execution", "executions", "leftover processes"),
        Section::Config => ("config file", "config files", ""),
        _ => ("item", "items", "noted"),
    };
    let counted = counted(count, one, many);
    match noted {
        0 => counted,
        noted => format!("{counted}, {noted} {noted_as}"),
    }
}

fn counted(count: usize, one: &str, many: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        count => format!("{count} {many}"),
    }
}

fn plural(kind: Kind) -> String {
    match kind {
        Kind::Repository => "repositories".to_owned(),
        kind => format!("{}s", kind.noun()),
    }
}

#[cfg(test)]
mod tests;
