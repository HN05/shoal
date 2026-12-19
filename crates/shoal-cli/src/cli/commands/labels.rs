mod change;
mod deletion;

use anyhow::Result;

pub(super) use change::{create, edit};
pub(super) use deletion::delete;

use crate::{
    cli::{
        args::repository::{LabelLsArgs, RepositoryArgs},
        client,
        commands::items::select_repo_context,
        context::CommandContext,
        leaf::{Effect, LeafCommand},
        output::{self, Palette, Style},
    },
    forge::conventions::labels::{Label, LabelSource},
};

impl LeafCommand for LabelLsArgs {
    const PATH: &'static [&'static str] = &["label", "ls"];
    const EFFECT: Effect = Effect::Read;
    type Output = Vec<Label>;
}

pub(super) async fn list(
    ctx: &CommandContext<LabelLsArgs>,
    repository: RepositoryArgs,
) -> Result<i32> {
    let target = select_repo_context(ctx, repository.repo).await?;
    let labels = ctx
        .progress("Reading labels", client::labels(&ctx.paths, target))
        .await?;
    let palette = Palette::stdout(ctx.json);
    let width = output::stdout_width(ctx.json);
    ctx.show(labels, |labels| {
        for line in lines(labels, palette, width) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}

fn lines(labels: &[Label], palette: Palette, width: Option<usize>) -> Vec<String> {
    if labels.is_empty() {
        return vec!["No labels".to_owned()];
    }
    let columns = Columns::of(labels);
    let groups = [
        (LabelSource::Repository, "Repository labels"),
        (LabelSource::Inherited, "Inherited labels"),
    ];
    let mut lines = Vec::new();
    for (source, heading) in groups {
        let rows: Vec<String> = (labels.iter())
            .filter(|label| label.source == source)
            .map(|label| columns.row(label))
            .map(|row| match width {
                Some(width) => shoal_text::cut_width(row, width),
                None => row,
            })
            .collect();
        if rows.is_empty() {
            continue;
        }
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(palette.paint(Style::Heading, heading));
        lines.extend(rows);
    }
    lines
}

const EXCLUSIVE: &str = "exclusive";

struct Columns {
    name: usize,
    color: usize,
    exclusive: bool,
}

impl Columns {
    fn of(labels: &[Label]) -> Self {
        let widest = |width: fn(&Label) -> usize| labels.iter().map(width).max().unwrap_or(0);
        Self {
            name: widest(|label| shoal_text::width(&label.name)),
            color: widest(|label| shoal_text::width(&label.color)),
            exclusive: labels.iter().any(|label| label.exclusive),
        }
    }

    fn row(&self, label: &Label) -> String {
        let marker = if label.exclusive { EXCLUSIVE } else { "" };
        let exclusive = self
            .exclusive
            .then(|| shoal_text::pad(marker, EXCLUSIVE.len()));
        let cells = [
            Some(shoal_text::pad(&label.name, self.name)),
            Some(shoal_text::pad(&label.color, self.color)),
            exclusive,
            Some(label.description.clone()),
        ];
        let line = cells.into_iter().flatten().collect::<Vec<_>>().join("  ");
        line.trim_end().to_owned()
    }
}

#[cfg(test)]
mod tests;
