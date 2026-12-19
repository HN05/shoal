use schemars::JsonSchema;
use serde::Deserialize;
use shoal_client::{
    approvals,
    connection::Daemon,
    operations::{Followed, Following},
};
use shoal_protocol::{
    approvals::{ApprovalRequest, DecisionStatus, Duplicate, ProposalDecision, Undecided},
    forge::conventions::labels::change::LabelColor,
    protocol::{
        ErrorCode, RemoteError,
        operations::{Ended, Failure, OperationRef},
    },
    space_names::SpaceSelector,
};

use super::selectors::ApprovalSelector;

use crate::{
    current,
    declaration::{Declaration, Effect, Method},
    session::Context,
};

/// List the pending approval requests the caller decides, or those of a
/// space.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for List {
    const NAME: &'static str = "shoal/approvals/list";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::list");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("space");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = Vec<ApprovalRequest>;
}

impl Method for List {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<Vec<ApprovalRequest>> {
        let space = current::optional_space(context, self.space).await?;
        approvals::list(&context.daemon, space).await
    }
}

/// Read an approval request.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Show {
    pub request: ApprovalSelector,
}

impl Declaration for Show {
    const NAME: &'static str = "shoal/approvals/show";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::show");
    const EFFECT: Effect = Effect::Read;
    const TARGET: Option<&'static str> = Some("request");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = ApprovalRequest;
}

impl Method for Show {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ApprovalRequest> {
        Ok(*approvals::show(&context.daemon, self.request.0).await?)
    }
}

/// Approve a pending request the caller decides. A proposal opens with
/// `title` and `body` in place of its own, and a label proposal with
/// `name`, `color` and `description`; an approved command runs with
/// the client's environment, without secrets. An approved push answers
/// once it ran, with the request as its end decided it.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Approve {
    pub request: ApprovalSelector,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<LabelColor>,
    /// A proposed label's new description; empty clears it.
    #[serde(default)]
    pub description: Option<String>,
}

impl Declaration for Approve {
    const NAME: &'static str = "shoal/approvals/approve";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::decide");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("request");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = ApprovalRequest;
}

impl Method for Approve {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ApprovalRequest> {
        let details = ProposalDecision {
            title: self.title,
            body: self.body,
            name: self.name,
            color: self.color,
            description: self.description,
            ..ProposalDecision::default()
        };
        decide(context, self.request, true, details).await
    }
}

/// Deny a pending request the caller decides, with `reason`, or as a
/// duplicate of an issue or another request.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Deny {
    pub request: ApprovalSelector,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub duplicate_of: Option<Duplicate>,
}

impl Declaration for Deny {
    const NAME: &'static str = "shoal/approvals/deny";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::decide");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("request");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = ApprovalRequest;
}

impl Method for Deny {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ApprovalRequest> {
        let details = ProposalDecision {
            reason: self.reason,
            duplicate_of: self.duplicate_of,
            ..ProposalDecision::default()
        };
        decide(context, self.request, false, details).await
    }
}

async fn decide<D: Daemon>(
    context: &Context<D>,
    request: ApprovalSelector,
    approve: bool,
    details: ProposalDecision,
) -> anyhow::Result<ApprovalRequest> {
    let env = context.env().clone();
    let decided = approvals::decide(&context.daemon, request.0, approve, None, details, env);
    settled(&context.daemon, *decided.await?).await
}

/// `request` once its decision settles. An approved push runs in an
/// operation, on the machine of the space that asked, whose end decides
/// the request.
async fn settled(
    daemon: &impl Daemon,
    request: ApprovalRequest,
) -> anyhow::Result<ApprovalRequest> {
    let Some(operation) = request.operation.clone() else {
        return Ok(request);
    };
    if request.status != DecisionStatus::Pending {
        return Ok(request);
    }
    let operation = OperationRef::in_space(operation, SpaceSelector::id(&request.space_id));
    let mut following = Following::open(daemon, operation, 0).await?;
    loop {
        match following.next().await? {
            Followed::Event(_) => {}
            Followed::Ended(Ended::Succeeded(outcome)) => {
                return Ok(*Box::<ApprovalRequest>::try_from(*outcome)?);
            }
            Followed::Ended(Ended::Failed(failure)) => return Err(failed(failure)),
        }
    }
}

fn failed(failure: Failure) -> anyhow::Error {
    match failure {
        Failure::Refused { code, message } => RemoteError { code, message }.into(),
        Failure::Approval { request } => Undecided(request).into(),
        failure => anyhow::anyhow!(
            "{}",
            failure.message().unwrap_or("the approved operation failed")
        ),
    }
}

/// Pass a request the caller would decide to the next party above that may
/// decide it, as the space `space`, else the caller's own.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Escalate {
    pub request: ApprovalSelector,
    #[serde(default)]
    pub space: Option<SpaceSelector>,
}

impl Declaration for Escalate {
    const NAME: &'static str = "shoal/approvals/escalate";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::escalate");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("request");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = ApprovalRequest;
}

impl Method for Escalate {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ApprovalRequest> {
        let space = current::own_space(context, self.space).await?;
        Ok(*approvals::escalate(&context.daemon, space, self.request.0, None).await?)
    }
}

/// Withdraw a pending request that the caller's space, or a space below
/// it, made.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Withdraw {
    pub request: ApprovalSelector,
}

impl Declaration for Withdraw {
    const NAME: &'static str = "shoal/approvals/withdraw";
    const CLIENT: Option<&'static str> = Some("shoal_client::approvals::withdraw");
    const EFFECT: Effect = Effect::Write;
    const TARGET: Option<&'static str> = Some("request");
    const ERRORS: &'static [ErrorCode] = &[ErrorCode::NotFound, ErrorCode::ScopeDenied];
    type Result = ApprovalRequest;
}

impl Method for Withdraw {
    async fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> anyhow::Result<ApprovalRequest> {
        let daemon = &context.daemon;
        let space = SpaceSelector::id(&approvals::show(daemon, self.request.0).await?.space_id);
        Ok(*approvals::withdraw(daemon, space, self.request.0).await?)
    }
}
