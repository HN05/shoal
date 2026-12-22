use super::*;
use anyhow::Context;
use shoal_protocol::{config::repo::ConfigLayer, labels::EditTarget};

impl Inventory<'_> {
    pub(super) async fn removable(&self, target: Option<EditTarget>) -> Result<Report> {
        let mut report = Report::default();
        let source = match target {
            None => {
                let Some(Location::Space(id)) = self.context else {
                    return Ok(report);
                };
                let spaces = Spaces::readable(self.manager, self.caller).await?;
                if let Some(space) = spaces.members.iter().find(|space| space.id == *id) {
                    let mut group = Group::new(
                        Selector::Space(space.number),
                        Owner::Space,
                        Sources::default(),
                    );
                    group.labels.extend(&space.labels, Source::Record);
                    report.entities.push(group);
                }
                Source::Record
            }
            Some(EditTarget::Worktree(number)) => {
                self.worktrees(&format!("w{number}"), &mut report, false)
                    .await?;
                Source::Record
            }
            Some(target) => {
                report = self.groups(&target.selector()).await?;
                Source::Config(self.edit_layer(&target).await?)
            }
        };
        for group in &mut report.entities {
            group
                .labels
                .0
                .retain(|_, sources| sources.contains(&source));
        }
        report.aggregate();
        Ok(report)
    }

    async fn edit_layer(&self, target: &EditTarget) -> Result<ConfigLayer> {
        match target {
            EditTarget::Repository(_) => Ok(ConfigLayer::SharedRepository),
            EditTarget::Machine(_) => Ok(ConfigLayer::GlobalConfig),
            EditTarget::Profile(_) | EditTarget::Resource(_) => {
                let (settings, _) =
                    label_context::settings(self.manager, self.caller, self.context).await?;
                let stack = self.stack(settings).await?;
                let layer = stack.label_layer(target).context("unknown label target")?;
                Ok(if layer.is_repository() {
                    ConfigLayer::LocalConfig
                } else {
                    ConfigLayer::GlobalConfig
                })
            }
            EditTarget::Worktree(_) => unreachable!(),
        }
    }
}
