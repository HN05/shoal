use std::path::PathBuf;

use clap::{Args, Subcommand};
use shoal_refs::BranchName;

use crate::cli::args::space_arg::SpaceArg;
use crate::{
    agent::Agent,
    cli::args::{
        AgentParser, BodyArgs, ConfirmationArgs, ItemArg, ModelArgs, issue_arg, issue_input,
        item_input, pull_input,
    },
};
use shoal_protocol::protocol::NewBranch;
use shoal_selectors::{Kind, Position, Selector};

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum BranchCommand {
    /// Rename a workspace's Git branch; the workspace keeps its name and
    /// worktree directory.
    #[command(allow_missing_positional = true)]
    Rename(BranchRenameArgs),
    /// Give a workspace at a commit, such as a fork PR's, a new branch of
    /// the repository at its HEAD, so it can push and open a PR; the
    /// workspace keeps its name, worktree, links and agent.
    #[command(allow_missing_positional = true)]
    Create(BranchCreateArgs),
    /// Show, set or clear the workspace a stacked workspace builds on.
    #[command(args_conflicts_with_subcommands = true)]
    Base(BranchBaseArgs),
    /// List the branches on the forge of the space's repository, or another
    /// one, with what decides whether each can go: whether the default
    /// branch has its changes, the open PRs it is the head of and the space
    /// whose branch it is. Local branches are Git's.
    Ls(BranchLsArgs),
    /// Delete branches on the forge of the space's repository, or another
    /// one, each at the commit it points to; one that cannot go keeps them
    /// all. A workspace process deletes them as its `push` permission allows,
    /// and keeps its local branch.
    Delete(BranchDeleteArgs),
}

#[derive(Debug, Args)]
pub struct BranchRenameArgs {
    /// Use this workspace instead of the one containing the current directory.
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// New literal Git branch name.
    pub branch: String,
}

#[derive(Debug, Args)]
pub struct BranchCreateArgs {
    /// Use this workspace instead of the one containing the current directory.
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Literal Git branch name, which no local or remote branch has.
    #[arg(required_unless_present = "head")]
    pub branch: Option<String>,
    /// Give a fork PR's workspace the branch `pr-<number>`, which pushes to
    /// the PR's head branch in the fork, where the PR lets maintainers push.
    #[arg(long)]
    pub head: bool,
}

impl BranchCreateArgs {
    /// The workspace and the branch it takes. With `--head`, a lone
    /// argument names the workspace.
    pub fn new_branch(&self) -> anyhow::Result<(Option<SpaceArg>, NewBranch)> {
        match (self.head, &self.workspace, &self.branch) {
            (false, workspace, Some(branch)) => {
                shoal_core::worktree_names::branch_name(branch)?;
                Ok((workspace.clone(), NewBranch::Named(branch.clone())))
            }
            (true, workspace, None) => Ok((workspace.clone(), NewBranch::PullHead)),
            (true, None, Some(workspace)) => {
                Ok((Some(SpaceArg::parse(workspace)?), NewBranch::PullHead))
            }
            (true, Some(_), Some(_)) => {
                anyhow::bail!("--head names its branch itself; give the workspace alone")
            }
            (false, _, None) => anyhow::bail!("name the branch, or give --head"),
        }
    }
}

#[derive(Debug, Args)]
pub struct BranchBaseArgs {
    #[command(subcommand)]
    pub command: Option<BaseCommand>,
    /// Use this workspace instead of the one containing the current directory.
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("space_or_repo").args(["space", "pr", "issue", "repo"])))]
pub struct BranchLsArgs {
    /// Space, a workspace or chat, whose repository to list; defaults to
    /// the current workspace or chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    #[command(flatten)]
    pub repo: TargetRepo,
    /// List only the branches whose changes the default branch has.
    #[arg(long, conflicts_with = "unmerged")]
    pub merged: bool,
    /// List only the branches whose changes the default branch lacks.
    #[arg(long)]
    pub unmerged: bool,
}

#[derive(Debug, Args)]
#[command(group(clap::ArgGroup::new("space_or_repo").args(["space", "pr", "issue", "repo"])))]
pub struct BranchDeleteArgs {
    /// Branches to delete, as `shoal branch ls` names them.
    #[arg(required_unless_present = "merged", value_name = "BRANCH")]
    pub branches: Vec<BranchName>,
    /// Space, a workspace or chat, whose repository to delete them in;
    /// defaults to the current workspace or chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    #[command(flatten)]
    pub repo: TargetRepo,
    /// Delete merged branches that no workspace or open PR uses. Skip the
    /// default branch and protected branches.
    #[arg(long, conflicts_with_all = ["branches", "force"])]
    pub merged: bool,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
    /// Delete named branches even where the default branch lacks their changes.
    #[arg(long)]
    pub force: bool,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum BaseCommand {
    /// Record the workspace whose branch this workspace builds on.
    Set(BaseSetArgs),
    /// Remove the recorded base workspace.
    Clear(BaseClearArgs),
}

#[derive(Debug, Args)]
pub struct BaseSetArgs {
    /// Workspace number or ID, or a branch, in the same repository;
    /// omit to choose one.
    pub base: Option<String>,
    /// Use this workspace instead of the one containing the current directory.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct BaseClearArgs {
    /// Use this workspace instead of the one containing the current directory.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ChangesCommand {
    /// Show or change a workspace's branch and the branch it builds on.
    Branch {
        #[command(subcommand)]
        command: BranchCommand,
    },
    /// Show changes for a workspace, PR or thread.
    ///
    /// Default to the worktree containing the current directory.
    /// Compare the workspace with its branch's fork point. For a PR, show the diff
    /// from the forge. Use --thread to see the edits agents made for a thread.
    Diff(DiffArgs),
    /// Check whether the branch merges cleanly into another branch.
    ///
    /// Compares committed HEAD with the target: by default the base workspace's
    /// branch, otherwise the default branch. Exits 1 on conflicts.
    Conflicts(ConflictsArgs),
    /// Review a workspace's committed changes or a PR; each finding is a thread.
    Review {
        #[command(subcommand)]
        command: ReviewCommand,
    },
    /// Open, edit, comment on, close or reopen a PR.
    Pr {
        #[command(subcommand)]
        command: PrCommand,
    },
    /// Open, edit, comment on, close or reopen an issue.
    Issue {
        #[command(subcommand)]
        command: IssueCommand,
    },
    /// List, start, rerun or cancel CI runs.
    Ci {
        #[command(subcommand)]
        command: crate::cli::args::ci::CiCommand,
    },
    /// Merge a PR or merge a workspace locally if it has no open linked PR.
    ///
    /// For a space, Shoal merges the open PR linked as assigned or opened.
    /// If several qualify, specify a PR by number or URL. Without an open PR,
    /// Shoal merges the workspace branch into the local default branch.
    ///
    /// You merge a PR with your own login; a workspace process merges as
    /// the agent account, as its `merge` permission allows, and pushes a
    /// local merge as its `push` permission allows.
    Merge(crate::cli::args::merge::MergeArgs),
    /// Undo the last local merge before pushing the default branch.
    Unmerge(UnmergeArgs),
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// A space, such as s3, or its ID; or a PR, such as pr12, or its URL,
    /// whose diff its forge serves, and pr alone for the space's linked PR.
    #[arg(value_name = "SPACE|PR")]
    pub target: Option<crate::cli::args::diff_target::DiffTarget>,
    /// Show the changes of the space this issue, by number or URL, is
    /// assigned to or was opened by.
    #[arg(short = 'i', long, value_name = "NUMBER_OR_URL", value_parser = issue_input, conflicts_with = "target")]
    pub issue: Option<crate::forge::items::reference::ItemInput>,
    /// Show the changes made for this thread instead, such as s3/t4.
    #[arg(long, conflicts_with_all = ["target", "issue"])]
    pub thread: Option<shoal_protocol::threads::ThreadNumber>,
    /// Only those made since this post of the thread, numbered as shoal
    /// view thread shows them.
    #[arg(long, value_name = "POST", requires = "thread")]
    pub since: Option<u32>,
}

#[derive(Debug, Args)]
pub struct ConflictsArgs {
    /// Branch or commit to merge into.
    pub target: Option<String>,
    /// Check this workspace. Defaults to the worktree containing the current directory.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct UnmergeArgs {
    /// Undo this workspace's merge. Defaults to the worktree containing the current directory.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ReviewCommand {
    /// Ask a reviewer for a review of a workspace's committed HEAD or a PR.
    ///
    /// It wakes the target's reviewer at the new head, or starts one in a
    /// workspace at that commit. Its findings arrive as a message.
    Request(ReviewRequestArgs),
    /// Submit your pending review: its comments reach the workspace's agent
    /// together, and the review gates count it at the workspace's HEAD.
    Submit(ReviewSubmitArgs),
    /// List reviews with their state and unresolved findings, newest first.
    Ls(ReviewLsArgs),
    /// Cancel a queued or running review, or drop a pending one with its
    /// comments; defaults to the space's, else your only pending review.
    Cancel(ReviewCancelArgs),
    /// Publish a finished review to its PR, as a comment review of the
    /// commit it covers.
    ///
    /// A review of one commit of a series publishes with the series' other
    /// reviews, each as a review of its own commit. A finding on a line the
    /// PR's changes show becomes a line comment; the others go in the body.
    /// Each line comment's thread then stays in sync with its finding:
    /// replies and resolves reach the other side.
    Publish(ReviewPublishArgs),
    /// Vouch for a review whose reviewer an agent influenced, so it attests
    /// its commit again; only you vouch.
    ///
    /// The vouch covers the influences so far. A later one leaves the
    /// review unattested until you vouch again.
    Vouch(ReviewVouchArgs),
}

#[derive(Debug, Args)]
pub struct ReviewRequestArgs {
    /// Space whose work to review, a workspace or a chat with one linked
    /// PR, by number or ID, or a PR URL; defaults to the current space or a
    /// picker.
    pub target: Option<String>,
    /// Review this PR, in the workspace that owns its head branch when one
    /// does.
    #[arg(long, value_name = "NUMBER_OR_URL", conflicts_with = "target", value_parser = pull_input)]
    pub pr: Option<ItemArg>,
    /// Registered repository of the PR; defaults to the URL's repository or the current checkout or space.
    #[arg(short = 'r', long = "repo")]
    pub repository: Option<String>,
    /// Review with this agent, overriding [review] agent; another agent
    /// than the reviewer's starts a second reviewer.
    #[arg(short = 'a', long, value_parser = AgentParser)]
    pub agent: Option<Agent>,
    #[command(flatten)]
    pub model: ModelArgs,
}

#[derive(Debug, Args)]
pub struct ReviewSubmitArgs {
    /// Workspace whose pending review to submit; defaults to the one
    /// this runs in, else your only one.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Approve the work, which a review without comments needs to
    /// count for the review gates.
    #[arg(long)]
    pub approve: bool,
    /// The review's summary.
    #[command(flatten)]
    pub body: crate::cli::args::BodyArgs,
}

#[derive(Debug, Args)]
pub struct ReviewLsArgs {
    /// Space whose reviews to list, a workspace or a chat, whose reviews
    /// are those of its linked PRs; defaults to the current workspace or
    /// chat, else every review.
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// List the reviews of this registered repository's workspaces.
    #[arg(short = 'r', long = "repo", conflicts_with_all = ["space", "ItemSpace"])]
    pub repository: Option<String>,
}

fn review_selector(text: &str) -> Result<Selector, String> {
    Position::of(&[Kind::Review])
        .parse(text)
        .map_err(|refusal| refusal.to_string())
}

#[derive(Debug, Args)]
pub struct ReviewVouchArgs {
    /// Review: its selector, such as s3/review2, or review2 or 2 in this space.
    #[arg(value_parser = review_selector)]
    pub review: Selector,
    /// Withdraw your vouch.
    #[arg(long)]
    pub undo: bool,
}

#[derive(Debug, Args)]
pub struct ReviewCancelArgs {
    /// Review: its selector, such as s3/review2, or review2 or 2 in this space.
    #[arg(conflicts_with = "ItemSpace", value_parser = review_selector)]
    pub review: Option<Selector>,
    /// Space, a workspace or chat, whose review to cancel; defaults to
    /// the current workspace or chat, or a picker.
    #[arg(short = 's', long, conflicts_with = "review")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
}

#[derive(Debug, Args)]
pub struct ReviewPublishArgs {
    /// Review: its selector, such as s3/review2, or review2 or 2 in this
    /// space; defaults to the space's newest.
    #[arg(conflicts_with = "ItemSpace", value_parser = review_selector)]
    pub review: Option<Selector>,
    /// Space, a workspace or chat, whose newest review to publish;
    /// defaults to the current workspace or chat, or a picker.
    #[arg(short = 's', long, conflicts_with = "review")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Publish without syncing the findings with their forge threads.
    #[arg(long)]
    pub no_sync: bool,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum PrCommand {
    /// List or search the PRs of the workspace's repository or another one: best matches first
    /// for a search with text where the forge ranks them, else newest first.
    Ls(PrLsArgs),
    /// Push the workspace branch, open a PR for it or find its open PR, and link it.
    Open(PrOpenArgs),
    /// Open a PR that reverts a merged PR.
    ///
    /// The forge opens it where it reverts PRs, as shoal forge capabilities
    /// shows; otherwise Shoal reverts the merge with git revert on a new
    /// branch in a new workspace, which goes once the revert merges.
    Revert(PrRevertArgs),
    /// Change a PR's title, description, base, labels, reviewers, assignees, milestone or draft state.
    Edit(PrEditArgs),
    /// List the users and teams who can review a PR, named as --add-reviewer takes them.
    Reviewers(PrReviewersArgs),
    /// Comment on a PR, or edit a comment you wrote.
    Comment(PrCommentArgs),
    /// Review a PR: a body, comments on lines of its diff and a verdict.
    ///
    /// Approving and requesting changes use your own login; a workspace
    /// process gives them as the host's `review_token`, as its `pr_review`
    /// permission allows.
    Review(PrReviewArgs),
    /// Add a reaction to a PR or one of its comments, or remove it.
    React(PrReactArgs),
    /// Reply in the thread of a review comment.
    Reply(PrReplyArgs),
    /// Resolve the thread of a review comment, after replying with the body given.
    Resolve(PrResolveArgs),
    /// Unresolve the thread of a review comment.
    Unresolve(PrUnresolveArgs),
    /// Close a PR without merging it.
    Close(PrCloseArgs),
    /// Reopen a closed PR.
    Reopen(PrReopenArgs),
    /// Update a PR's branch from its base on the forge.
    Update(PrUpdateArgs),
}

#[derive(Debug, Args)]
pub struct PrOpenArgs {
    /// Use this workspace instead of the one containing the current directory.
    #[arg(short = 'w', long)]
    pub workspace: Option<SpaceArg>,
    #[command(flatten)]
    pub pull: OpenPullArgs,
}

#[derive(Debug, Args)]
pub struct PrRevertArgs {
    #[command(flatten)]
    pub item: RevertedPr,
    #[command(flatten)]
    pub revert: RevertArgs,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrEditArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub edit: PrChanges,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrReviewersArgs {
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrCommentArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Replace the body of this comment or inline comment instead, by
    /// the post number `shoal view` shows for it.
    #[arg(long, value_name = "POST")]
    pub edit: Option<u32>,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrReviewArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub review: ReviewArgs,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrReactArgs {
    #[command(flatten)]
    pub reaction: ReactArgs,
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrReplyArgs {
    /// Post number of any comment in the thread, as `shoal view` shows it.
    pub post: u32,
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub body: BodyArgs,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrResolveArgs {
    /// Post number of any comment in the thread, as `shoal view` shows it.
    pub post: u32,
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub confirmation: ConfirmationArgs,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrUnresolveArgs {
    /// Post number of any comment in the thread, as `shoal view` shows it.
    pub post: u32,
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrCloseArgs {
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrReopenArgs {
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(pull_input)))]
pub struct PrUpdateArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    /// How to take in the base's commits.
    #[arg(short = 'X', long, value_enum, default_value = "merge")]
    pub method: crate::forge::items::action::UpdateMethod,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum IssueCommand {
    /// List or search the issues of the workspace's repository or another one: best matches
    /// first for a search with text where the forge ranks them, else newest first.
    Ls(IssueLsArgs),
    /// Open an issue in the space's repository or another one.
    Open(IssueOpenArgs),
    /// Change an issue's title, description, labels, assignees or milestone.
    Edit(IssueEditArgs),
    /// Comment on an issue, or edit a comment you wrote.
    Comment(IssueCommentArgs),
    /// Add a reaction to an issue or one of its comments, or remove it.
    React(IssueReactArgs),
    /// Close an issue.
    Close(IssueCloseArgs),
    /// Reopen a closed issue.
    Reopen(IssueReopenArgs),
}

#[derive(Debug, Args)]
pub struct IssueOpenArgs {
    /// Space, a workspace or chat, that opens it; defaults to the current
    /// workspace or chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
    /// Open it in another repository: OWNER/NAME on the space's forge, or
    /// a repository URL on any forge.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
    /// Issue title.
    #[arg(long)]
    pub title: String,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Add a label; repeat for more.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Assign a user; repeat for more.
    #[arg(long = "assignee", value_name = "LOGIN")]
    pub assignees: Vec<String>,
    /// Set the milestone, by its title.
    #[arg(long, value_name = "TITLE")]
    pub milestone: Option<String>,
    /// Assign the new issue to the space.
    #[arg(long)]
    pub link: bool,
    /// Record that an issue or PR, by number or URL, blocks the new issue;
    /// repeat for more.
    #[arg(long = "blocker", value_name = "ITEM", value_parser = item_input)]
    pub blockers: Vec<ItemArg>,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(issue_arg)))]
pub struct IssueEditArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub edit: EditArgs,
    /// Record that an issue or PR, by number or URL, blocks the issue;
    /// repeat for more.
    #[arg(long, value_name = "ITEM", value_parser = item_input)]
    pub add_blocker: Vec<ItemArg>,
    /// Remove an issue or PR, by number or URL, as a blocker of the issue,
    /// whoever recorded it; repeat for more.
    #[arg(long, value_name = "ITEM", value_parser = item_input)]
    pub remove_blocker: Vec<ItemArg>,
    /// Record an issue, by number or URL, as a sub-issue of the issue;
    /// repeat for more.
    #[arg(long, value_name = "ISSUE", value_parser = item_input)]
    pub add_sub_issue: Vec<ItemArg>,
    /// Stop recording an issue, by number or URL, as a sub-issue of the
    /// issue; repeat for more.
    #[arg(long, value_name = "ISSUE", value_parser = item_input)]
    pub remove_sub_issue: Vec<ItemArg>,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(issue_arg)))]
pub struct IssueCommentArgs {
    #[command(flatten)]
    pub item: ItemSelector,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Replace the body of this comment instead, by the post number
    /// `shoal view` shows for it.
    #[arg(long, value_name = "POST")]
    pub edit: Option<u32>,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(issue_arg)))]
pub struct IssueReactArgs {
    #[command(flatten)]
    pub reaction: ReactArgs,
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(issue_arg)))]
pub struct IssueCloseArgs {
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
#[command(mut_arg("item", |arg| arg.value_parser(issue_arg)))]
pub struct IssueReopenArgs {
    #[command(flatten)]
    pub item: ItemSelector,
}

#[derive(Debug, Args)]
pub struct ReactArgs {
    /// Reaction: +1, -1, laugh, hooray, confused, heart, rocket or eyes, or a
    /// name the forge has.
    #[arg(allow_negative_numbers = true)]
    pub reaction: String,
    /// React to this comment or inline comment instead, by the post
    /// number `shoal view` shows for it.
    #[arg(long, value_name = "POST")]
    pub post: Option<u32>,
    /// Remove the reaction.
    #[arg(long)]
    pub remove: bool,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Text the forge searches for in titles and descriptions.
    #[arg(value_name = "TEXT")]
    pub query: Vec<String>,
    /// How to match TEXT: by its words, by what it means where the forge
    /// searches by meaning, as shoal forge capabilities shows, or both ways,
    /// which matches by words alone on a forge without that search.
    #[arg(long = "match", value_enum, default_value_t = crate::forge::items::list::Matching::Both)]
    pub matching: crate::forge::items::list::Matching,
    /// Search another repository: a registered repository's number or name, OWNER/NAME
    /// on the current repository's forge, or a repository URL on any forge;
    /// defaults to the current workspace's or checkout's repository.
    #[arg(short = 'r', long, value_name = "REPOSITORY")]
    pub repo: Option<String>,
    /// Which items to list; closed includes merged PRs.
    #[arg(long, value_enum, default_value_t = crate::forge::items::list::StateFilter::Open)]
    pub state: crate::forge::items::list::StateFilter,
    /// List only items with this label; repeat for items with every one.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// List only items this login opened.
    #[arg(long, value_name = "LOGIN")]
    pub author: Option<String>,
    /// List at most this many items.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u16).range(1..=1000))]
    pub limit: u16,
}

#[derive(Debug, Args)]
pub struct ItemSelector {
    /// Its selector, such as i42 or pr42, or a bare number, or its URL;
    /// defaults to the linked one.
    #[arg(value_parser = item_input)]
    pub item: Option<ItemArg>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long, conflicts_with = "repo")]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub repo: TargetRepo,
}

// Any repository to act in instead of the space's, which conflicts with the
// flag that names a space where it is flattened.
#[derive(Debug, Default, Args)]
pub struct TargetRepo {
    /// Act in this repository: a registered repository's number or name, OWNER/NAME on
    /// the current repository's forge, or a repository URL on any forge;
    /// workspace processes read it, and change only their own.
    #[arg(id = "repo", short = 'r', long = "repo", value_name = "REPOSITORY")]
    pub name: Option<String>,
}

#[derive(Debug, Args)]
pub struct RevertedPr {
    /// Number or URL; defaults to the linked one.
    #[arg(value_parser = pull_input)]
    pub item: Option<ItemArg>,
    /// Space, a workspace or chat, to use; defaults to the current workspace or
    /// chat, or a picker.
    #[arg(short = 's', long)]
    pub space: Option<SpaceArg>,
}

#[derive(Debug, Args)]
pub struct OpenPullArgs {
    /// PR title; defaults to the linked issue's title, then the last commit's subject.
    #[arg(long)]
    pub title: Option<String>,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Base branch; defaults to the base workspace's branch, then the default branch.
    #[arg(long)]
    pub base: Option<BranchName>,
    /// Open the PR as a draft, overriding [pr] draft.
    #[arg(long, overrides_with = "no_draft")]
    pub draft: bool,
    /// Open the PR ready for review, overriding [pr] draft.
    #[arg(long, overrides_with = "draft")]
    pub no_draft: bool,
    /// Add a label; repeat for more.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Request a review; repeat for more.
    #[arg(long = "reviewer", value_name = "LOGIN")]
    pub reviewers: Vec<String>,
    /// Assign a user; repeat for more.
    #[arg(long = "assignee", value_name = "LOGIN")]
    pub assignees: Vec<String>,
    /// Set the milestone, by its title.
    #[arg(long, value_name = "TITLE")]
    pub milestone: Option<String>,
}

#[derive(Debug, Args)]
pub struct RevertArgs {
    /// PR title; defaults to Revert "<title of the reverted PR>".
    #[arg(long)]
    pub title: Option<String>,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Open the PR as a draft, overriding [pr] draft.
    #[arg(long, overrides_with = "no_draft")]
    pub draft: bool,
    /// Open the PR ready for review, overriding [pr] draft.
    #[arg(long, overrides_with = "draft")]
    pub no_draft: bool,
    /// Add a label, instead of the reverted PR's labels; repeat for more.
    #[arg(long = "label", value_name = "LABEL")]
    pub labels: Vec<String>,
    /// Request a review; repeat for more.
    #[arg(long = "reviewer", value_name = "LOGIN")]
    pub reviewers: Vec<String>,
}

#[derive(Debug, Args)]
pub struct PrChanges {
    #[command(flatten)]
    pub edit: EditArgs,
    /// New base branch.
    #[arg(long)]
    pub base: Option<BranchName>,
    /// Request a review; repeat for more.
    #[arg(long = "add-reviewer", value_name = "LOGIN")]
    pub add_reviewers: Vec<String>,
    /// Withdraw a review request; repeat for more.
    #[arg(long = "remove-reviewer", value_name = "LOGIN")]
    pub remove_reviewers: Vec<String>,
    /// Mark the PR as a draft.
    #[arg(long, conflicts_with = "no_draft")]
    pub draft: bool,
    /// Mark the PR ready for review.
    #[arg(long)]
    pub no_draft: bool,
}

#[derive(Debug, Args)]
pub struct ReviewArgs {
    #[command(flatten)]
    pub verdict: VerdictArgs,
    #[command(flatten)]
    pub body: BodyArgs,
    /// Comment on a line of the PR's version of a file; repeat for more.
    #[arg(long = "line", num_args = 2, value_names = ["PATH:LINE", "BODY"])]
    pub lines: Vec<String>,
    /// Comment on a removed line, numbered in the base's version; repeat for more.
    #[arg(long = "old-line", num_args = 2, value_names = ["PATH:LINE", "BODY"])]
    pub old_lines: Vec<String>,
    /// Read more line comments from a JSON array; `-` reads standard input.
    #[arg(long, value_name = "PATH")]
    pub comments_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub struct VerdictArgs {
    /// Comment without approving or requesting changes.
    #[arg(long)]
    pub comment: bool,
    /// Approve the PR.
    #[arg(long)]
    pub approve: bool,
    /// Request changes; needs a body.
    #[arg(long)]
    pub request_changes: bool,
}

#[derive(Debug, Args)]
pub struct EditArgs {
    /// New title.
    #[arg(long)]
    pub title: Option<String>,
    #[command(flatten)]
    pub body: BodyArgs,
    #[command(flatten)]
    pub files: AttachArgs,
    /// Add a label; repeat for more.
    #[arg(long = "add-label", value_name = "LABEL")]
    pub add_labels: Vec<String>,
    /// Remove a label; repeat for more.
    #[arg(long = "remove-label", value_name = "LABEL")]
    pub remove_labels: Vec<String>,
    /// Assign a user; repeat for more.
    #[arg(long = "add-assignee", value_name = "LOGIN")]
    pub add_assignees: Vec<String>,
    /// Unassign a user; repeat for more.
    #[arg(long = "remove-assignee", value_name = "LOGIN")]
    pub remove_assignees: Vec<String>,
    /// Set the milestone, by its title.
    #[arg(long, value_name = "TITLE", conflicts_with = "clear_milestone")]
    pub milestone: Option<String>,
    /// Remove the milestone.
    #[arg(long)]
    pub clear_milestone: bool,
}

#[derive(Debug, Args)]
pub struct AttachArgs {
    /// Upload a file, as PATH or PATH#ALT_TEXT; repeat for more. Images and
    /// videos are shown, other files linked. It replaces the body's image
    /// references to the file, such as `![alt](shot.png)` relative to the body
    /// file or working directory, and otherwise follows the body.
    #[arg(long = "attach", value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub attach: Vec<String>,
}

#[derive(Debug, Args)]
pub struct PrLsArgs {
    #[command(flatten)]
    pub list: ListArgs,
}

#[derive(Debug, Args)]
pub struct IssueLsArgs {
    #[command(flatten)]
    pub list: ListArgs,
}

#[cfg(test)]
mod tests;
