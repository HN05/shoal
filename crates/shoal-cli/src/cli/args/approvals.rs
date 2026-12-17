use clap::{Args, Subcommand, ValueEnum};

use crate::cli::args::{repository::label_color, space_arg::SpaceArg};
use crate::{
    cli::args::{BodyArgs, issue_input},
    forge::conventions::labels::change::LabelColor,
    forge::items::reference::ItemInput,
};
use shoal_protocol::approvals::ApprovalNumber;

#[derive(Debug, Default, Args)]
pub struct ApprovalsArgs {
    /// Request, such as s3/ap2, or ap2 for one of your own space; omit to
    /// choose a request.
    #[arg(conflicts_with = "ItemSpace")]
    pub number: Option<ApprovalNumber>,
    /// List the requests and grants this space made or proposed, and the
    /// requests it decides.
    #[arg(short = 's', long, conflicts_with_all = ["number", "approval_action"])]
    pub space: Option<SpaceArg>,
    #[command(flatten)]
    pub by_item: crate::cli::args::space_arg::ItemSpace,
    /// Approve the recorded settings, open a proposed issue or PR, or make a
    /// proposed label change.
    #[arg(long, group = "approval_action", conflicts_with = "ItemSpace")]
    pub approve: bool,
    /// Deny the request.
    #[arg(long, group = "approval_action", conflicts_with = "ItemSpace")]
    pub deny: bool,
    /// Pass a request routed to this space up to the space above it or the user.
    #[arg(
        long,
        group = "approval_action",
        requires = "number",
        conflicts_with = "ItemSpace"
    )]
    pub escalate: bool,
    /// Withdraw a request no longer needed.
    #[arg(
        long,
        group = "approval_action",
        requires = "number",
        conflicts_with = "ItemSpace"
    )]
    pub withdraw: bool,
    /// Replace a proposed issue's or PR's title.
    #[arg(long, requires = "approve")]
    pub title: Option<String>,
    #[command(flatten)]
    pub body: BodyArgs,
    /// Replace the name a proposed label change gives the label.
    #[arg(long, requires = "approve")]
    pub name: Option<String>,
    /// Replace a proposed label's color: six hexadecimal digits, with or
    /// without a leading `#`.
    #[arg(long, requires = "approve", value_parser = label_color)]
    pub color: Option<LabelColor>,
    /// Replace a proposed label's description; an empty one clears it.
    #[arg(long, requires = "approve")]
    pub description: Option<String>,
    /// Tell the agent why its proposal was denied.
    #[arg(long, requires = "deny")]
    pub reason: Option<String>,
    /// Deny an issue proposal as a duplicate of this issue number or URL.
    #[arg(
        long,
        requires = "deny",
        conflicts_with = "duplicate_of_approval",
        value_parser = issue_input
    )]
    pub duplicate_of: Option<ItemInput>,
    /// Deny an issue proposal as a duplicate of another pending proposal,
    /// such as s3/ap2.
    #[arg(long, requires = "deny")]
    pub duplicate_of_approval: Option<ApprovalNumber>,
}

#[derive(Debug, Subcommand)]
#[command(defer = true)]
pub enum ApprovalsCommand {
    /// Withdraw a pending request the space's agent no longer needs.
    Withdraw(WithdrawArgs),
}

#[derive(Debug, Args)]
pub struct WithdrawArgs {
    /// Request, such as s3/ap2, or ap2 for one of your own space.
    pub number: ApprovalNumber,
}

/// What a picker key decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Decision {
    Approve,
    Deny,
}

impl From<Decision> for crate::workers::Decision {
    fn from(decision: Decision) -> Self {
        match decision {
            Decision::Approve => Self::Approve,
            Decision::Deny => Self::Deny,
        }
    }
}
