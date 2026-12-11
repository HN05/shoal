use anyhow::{Result, bail, ensure};
use clap::Args;

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    cli::args::{
        ConfirmationArgs,
        changes::TargetRepo,
        items::{ItemWord, ItemWords},
    },
    forge::items::{action::MergeMethod, link::LinkKind, reference::ItemInput},
};

#[derive(Debug, Args)]
pub struct MergeArgs {
    /// A PR, such as pr12 or 12, or its URL; pr alone for the assigned
    /// one. Omit to merge the space's work.
    #[arg(value_parser = ItemWords::prs(), value_name = "pr|PR|URL")]
    pub pr: Option<ItemWord>,
    /// Space, a workspace or chat, whose work merges, or whose repository a
    /// PR number is in; defaults to the current workspace or chat, or a
    /// picker.
    #[arg(short = 's', long, conflicts_with = "repo")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub repo: TargetRepo,
    /// How the work merges, by [merge] method when left out, and else a PR
    /// by the repository's default on the forge and a local merge by a
    /// fast-forward or merge commit.
    #[arg(short = 'X', long, value_enum)]
    pub method: Option<MergeMethod>,
    /// The commit message of a squash merge, local or on the forge.
    #[arg(long, conflicts_with = "cancel_auto")]
    pub message: Option<String>,
    /// Delete the PR's branch on the forge after merging.
    #[arg(long)]
    pub delete_branch: bool,
    /// Have the forge merge the PR once its required checks and approvals
    /// pass, or now when they already do.
    #[arg(long)]
    pub auto: bool,
    /// Withdraw the PR's automatic merge.
    #[arg(long, conflicts_with_all = ["method", "message", "delete_branch", "auto"])]
    pub cancel_auto: bool,
    /// Push the default branch to its upstream after a local merge,
    /// overriding [merge] push.
    #[arg(long, overrides_with = "no_push")]
    pub push: bool,
    /// Keep a local merge local, overriding [merge] push.
    #[arg(long, overrides_with = "push")]
    pub no_push: bool,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Merged {
    /// The space's work, through its PR or locally, as the daemon decides.
    Work,
    /// The PR a number or URL names, else the space's linked one.
    Pr(Option<ItemInput>),
    /// The current space's PR, `pr.`, which the daemon resolves.
    CurrentPr,
}

impl MergeArgs {
    pub fn merged(&self) -> Result<Merged> {
        self.ensure_one_path()?;
        match &self.pr {
            None => {
                ensure!(
                    self.repo.name.is_none(),
                    "--repo names the repository of a PR; pass its number"
                );
                Ok(Merged::Work)
            }
            Some(ItemWord::Kind(LinkKind::Pr)) => Ok(Merged::Pr(None)),
            Some(ItemWord::Current(shoal_selectors::Current::Pr)) => Ok(Merged::CurrentPr),
            Some(ItemWord::Item(item)) if item.kind == LinkKind::Pr => {
                ensure!(
                    item.repository.is_none(),
                    "a merged PR is in the space's repository, or --repo's: name it without its repository, or by its URL"
                );
                Ok(Merged::Pr(Some(item.input.clone())))
            }
            Some(_) => bail!("{ONLY_PRS}"),
        }
    }

    pub fn push(&self) -> Option<bool> {
        (self.push || self.no_push).then_some(self.push)
    }

    /// Refuse flags of both paths together, which no merge takes, and a
    /// message that is empty or for a method that does not squash, before
    /// anything asks which space merges.
    fn ensure_one_path(&self) -> Result<()> {
        if let (Some(method), Some(_)) = (self.method, &self.message)
            && method != MergeMethod::Squash
        {
            bail!("--message is a squash merge's commit message; -X {method} does not squash");
        }
        ensure!(
            self.message
                .as_ref()
                .is_none_or(|message| !message.trim().is_empty()),
            "the merge message is empty"
        );
        let Some(local) = self.local_flag() else {
            return Ok(());
        };
        if let Some(pull) = self.pull_flag() {
            bail!(
                "{pull} applies to a PR merge and {local} to a local merge; pass the flags of one"
            );
        }
        Ok(())
    }

    pub fn ensure_pull_flags(&self, pr: &str) -> Result<()> {
        if let Some(flag) = self.local_flag() {
            bail!("{flag} applies to a local merge; this merge goes through {pr}");
        }
        Ok(())
    }

    pub fn ensure_local_flags(&self, space: &str) -> Result<()> {
        if let Some(flag) = self.pull_flag() {
            bail!("{flag} applies to a PR merge; {space} has no open PR, so it merges locally");
        }
        Ok(())
    }

    fn pull_flag(&self) -> Option<&'static str> {
        [
            (self.delete_branch, "--delete-branch"),
            (self.auto, "--auto"),
            (self.cancel_auto, "--cancel-auto"),
        ]
        .into_iter()
        .find_map(|(given, flag)| given.then_some(flag))
    }

    fn local_flag(&self) -> Option<&'static str> {
        match (self.push, self.no_push) {
            (true, _) => Some("--push"),
            (_, true) => Some("--no-push"),
            _ => None,
        }
    }
}

const ONLY_PRS: &str = "only PRs merge; pass a PR's selector or URL";

#[cfg(test)]
mod tests;
