use crate::cli::{context::Context, ui};
use anyhow::Result;
use shoal_protocol::{
    labels::{Owner, Query, Report, Source},
    refusal::Reason,
};
use shoal_selectors::Current;

pub(super) async fn query(ctx: &Context, target: Option<String>) -> Result<Query> {
    let Some(path) = target else {
        return Ok(Query::Count);
    };
    let mut resolved = Vec::new();
    for step in path.split('/') {
        let name = step.split_once(':').map_or(step, |(name, _)| name);
        let Some(current) = Current::parse(name) else {
            resolved.push(step.to_owned());
            continue;
        };
        let selector = current_name(ctx, current?).await?;
        resolved.push(format!("{selector}{}", &step[name.len()..]));
    }
    Ok(Query::Target(resolved.join("/")))
}

async fn current_name(ctx: &Context, current: Current) -> Result<String> {
    match ui::current_selector(ctx, current).await {
        Ok(selector) => Ok(selector.to_string()),
        Err(error)
            if matches!(current, Current::Machine | Current::Innermost)
                && Reason::of(&error) == Some(Reason::NotFound) =>
        {
            Ok("m.".to_owned())
        }
        Err(error) => Err(error),
    }
}

pub(super) fn render(report: &Report) {
    for note in &report.partial {
        eprintln!("Incomplete labels for {note}");
    }
    if report.entities.is_empty() && report.counts.is_empty() {
        outln!("No labels found.");
    }
    for line in lines(report) {
        outln!("{line}");
    }
}

fn lines(report: &Report) -> Vec<String> {
    let mut lines = Vec::new();
    for (label, counts) in &report.counts {
        let counts = counts
            .iter()
            .map(|(kind, count)| format!("{} {count}", name(*kind)))
            .collect::<Vec<_>>();
        lines.push(format!("{}  {}", label.escape_debug(), counts.join("  ")));
    }
    for entity in &report.entities {
        lines.push(entity.selector.clone());
        if entity.labels.is_empty() {
            lines.push("  No labels".into());
        }
        for (label, sources) in &entity.labels.0 {
            let sources = sources.iter().map(source).collect::<Vec<_>>();
            lines.push(format!(
                "  {}  ({})",
                label.escape_debug(),
                sources.join(", ")
            ));
        }
    }
    lines
}

fn source(source: &Source) -> String {
    match source {
        Source::Config(layer) => layer.to_string(),
        Source::State => "built-in".into(),
        Source::Record => "record".into(),
        Source::Forge => "forge".into(),
    }
}

fn name(kind: Owner) -> &'static str {
    match kind {
        Owner::Space => "space",
        Owner::Worktree => "worktree",
        Owner::Repository => "repository",
        Owner::Machine => "machine",
        Owner::Profile => "profile",
        Owner::Resource => "resource",
        Owner::Issue => "issue",
        Owner::Pr => "PR",
        Owner::Ci => "CI",
        Owner::Alert => "alert",
        Owner::Thread => "thread",
    }
}

#[cfg(test)]
mod tests;
