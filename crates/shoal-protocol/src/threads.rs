use std::{fmt, str::FromStr};

use anyhow::{Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_states::states;

pub use crate::alerts::Sender;
use crate::item_numbers::{ItemKind, ItemNumber};
use crate::model::{Located, Space};
use crate::space_names::SpaceName;
use crate::surfaces::Surface;

/// Longest post, in bytes; posts may span lines.
pub const MAX_POST_LEN: usize = crate::validate::MAX_AGENT_MESSAGE_LEN;
/// Most bytes a thread takes as JSON, which keeps it, with the response
/// around it, to one protocol frame.
pub const MAX_THREAD_BYTES: usize = crate::protocol::MAX_FRAME - 8 * 1024;

states!(
    /// A reaction a party gives a post of a Shoal thread, by the name
    /// every forge with reactions gives it.
    ReactionName: Variants {
        PlusOne => "+1",
        MinusOne => "-1",
        Laugh => "laugh",
        Hooray => "hooray",
        Confused => "confused",
        Heart => "heart",
        Rocket => "rocket",
        Eyes => "eyes",
    }
);

impl FromStr for ReactionName {
    type Err = anyhow::Error;

    fn from_str(name: &str) -> Result<Self> {
        match Self::ALL.iter().find(|reaction| reaction.as_str() == name) {
            Some(reaction) => Ok(*reaction),
            None => {
                let names: Vec<&str> = Self::ALL.iter().map(|reaction| reaction.as_str()).collect();
                bail!(
                    "a Shoal thread's post takes the reaction {}, not {name}",
                    names.join(", ")
                )
            }
        }
    }
}

/// The reaction `reaction` that the party `by` gave a post.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PostReaction {
    pub reaction: ReactionName,
    pub by: Holder,
}

states!(
    ThreadKind: ValueEnum {
        Question => "question",
        Request => "request",
        Review => "review",
    }
);

states!(
    OutcomeKind: ValueEnum {
        Answered => "answered",
        Done => "done",
        Fixed => "fixed",
        FalsePositive => "false-positive",
        WontFix => "wont-fix",
        Deferred => "deferred",
        Duplicate => "duplicate",
        Withdrawn => "withdrawn",
        Closed => "closed",
        Dismissed => "dismissed",
    }
);

states!(
    CloseCause {
        Completion => "completion",
        Removal => "removal",
    }
);

states!(
    Side {
        Opener => "opener",
        Holder => "holder",
    }
);

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Opener => Self::Holder,
            Self::Holder => Self::Opener,
        }
    }
}

states!(
    ThreadState: ValueEnum {
        Open => "open",
        Resolved => "resolved",
        All => "all",
    }
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Outcome {
    Answered,
    Done,
    Fixed,
    FalsePositive {
        reason: String,
    },
    WontFix {
        reason: String,
    },
    Deferred {
        issue: String,
    },
    Duplicate {
        of: ItemNumber,
    },
    Withdrawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    Closed {
        cause: CloseCause,
    },
    /// `login` resolved the finding's conversation on the forge, which
    /// counts as the user's agreement.
    Dismissed {
        login: String,
    },
}

impl Outcome {
    pub fn new(
        thread: ThreadKind,
        kind: OutcomeKind,
        of: Option<ItemNumber>,
        reason: Option<String>,
        issue: Option<String>,
    ) -> Result<Self> {
        if !thread.takes(kind) {
            bail!("a {thread} thread is never {kind}");
        }
        let present = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        let (reason, issue) = (present(reason), present(issue));
        Ok(match (kind, of, reason, issue) {
            (OutcomeKind::Answered, None, None, None) => Self::Answered,
            (OutcomeKind::Done, None, None, None) => Self::Done,
            (OutcomeKind::Fixed, None, None, None) => Self::Fixed,
            (OutcomeKind::FalsePositive, None, Some(reason), None) => {
                Self::FalsePositive { reason }
            }
            (OutcomeKind::WontFix, None, Some(reason), None) => Self::WontFix { reason },
            (OutcomeKind::Deferred, None, None, Some(issue)) => Self::Deferred { issue },
            (OutcomeKind::Duplicate, Some(of), None, None) => Self::Duplicate { of },
            (OutcomeKind::Withdrawn, None, reason, None) => Self::Withdrawn { reason },
            (OutcomeKind::Closed, ..) => {
                bail!("only Shoal closes threads, when a space that took part finishes or goes")
            }
            (OutcomeKind::Dismissed, ..) => {
                bail!("only Shoal dismisses a finding, when someone resolves it on the forge")
            }
            (kind, ..) => bail!("{kind} takes {}", kind.data()),
        })
    }

    pub fn kind(&self) -> OutcomeKind {
        match self {
            Self::Answered => OutcomeKind::Answered,
            Self::Done => OutcomeKind::Done,
            Self::Fixed => OutcomeKind::Fixed,
            Self::FalsePositive { .. } => OutcomeKind::FalsePositive,
            Self::WontFix { .. } => OutcomeKind::WontFix,
            Self::Deferred { .. } => OutcomeKind::Deferred,
            Self::Duplicate { .. } => OutcomeKind::Duplicate,
            Self::Withdrawn { .. } => OutcomeKind::Withdrawn,
            Self::Closed { .. } => OutcomeKind::Closed,
            Self::Dismissed { .. } => OutcomeKind::Dismissed,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Answered => "answered".into(),
            Self::Done => "done".into(),
            Self::Fixed => "fixed".into(),
            Self::FalsePositive { reason } => format!("false-positive: {reason}"),
            Self::WontFix { reason } => format!("wont-fix: {reason}"),
            Self::Deferred { issue } => format!("deferred to {issue}"),
            Self::Duplicate { of } => format!("duplicate of {}", of.thread()),
            Self::Withdrawn { reason: None } => "withdrawn".into(),
            Self::Withdrawn {
                reason: Some(reason),
            } => format!("withdrawn: {reason}"),
            Self::Closed {
                cause: CloseCause::Completion,
            } => "closed: a space that took part finished".into(),
            Self::Closed {
                cause: CloseCause::Removal,
            } => "closed: a space that took part was removed".into(),
            Self::Dismissed { login } => format!("dismissed by {login} on the forge"),
        }
    }
}

impl OutcomeKind {
    fn data(self) -> &'static str {
        match self {
            Self::Answered | Self::Done | Self::Fixed => "nothing",
            Self::FalsePositive | Self::WontFix => "--reason and nothing else",
            Self::Deferred => "--issue and nothing else",
            Self::Duplicate => "--of and nothing else",
            Self::Withdrawn => "only --reason",
            Self::Closed | Self::Dismissed => "nothing",
        }
    }
}

impl ThreadKind {
    pub fn settled(self) -> OutcomeKind {
        match self {
            Self::Question => OutcomeKind::Answered,
            Self::Request => OutcomeKind::Done,
            Self::Review => OutcomeKind::Fixed,
        }
    }

    pub fn takes(self, outcome: OutcomeKind) -> bool {
        match outcome {
            OutcomeKind::Answered => self == Self::Question,
            OutcomeKind::Done => self == Self::Request,
            OutcomeKind::Fixed
            | OutcomeKind::FalsePositive
            | OutcomeKind::WontFix
            | OutcomeKind::Deferred
            | OutcomeKind::Dismissed => self == Self::Review,
            OutcomeKind::Duplicate | OutcomeKind::Withdrawn | OutcomeKind::Closed => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadSpace {
    pub id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
}

impl ThreadSpace {
    pub fn here(id: SpaceId) -> Self {
        Self {
            id,
            name: None,
            number: None,
        }
    }

    pub fn of(space: &Space) -> Self {
        Self {
            id: space.id.clone(),
            name: Some(space.name.clone()),
            number: Some(space.number),
        }
    }

    pub fn located(located: Located) -> Self {
        match located {
            Located::Here(space) => Self::of(&space),
            Located::Elsewhere { space, .. } => Self {
                id: space.space.id,
                name: Some(space.space.name),
                number: Some(space.space.number),
            },
        }
    }

    pub fn label(&self) -> String {
        match (self.number, &self.name) {
            (Some(number), Some(name)) => crate::space_names::label(number, name),
            (None, Some(name)) => name.to_string(),
            _ => self.id.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Holder {
    User,
    Space(ThreadSpace),
}

impl Holder {
    pub fn space(&self) -> Option<&ThreadSpace> {
        match self {
            Self::User => None,
            Self::Space(space) => Some(space),
        }
    }

    pub fn is(&self, party: &SpaceId) -> bool {
        match self {
            Self::User => party.is_root(),
            Self::Space(space) => space.id == *party,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::User => "the user".into(),
            Self::Space(space) => space.label(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewPost {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<Surface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Answer {
    /// The post whose surface it answers. A new post without one answers
    /// the latest surface the other side posted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<i64>,
    pub action: String,
    /// A new post's values by input key; a recorded answer's whole context
    /// of the action, as its event carries it.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub values: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Post {
    pub id: i64,
    /// Its number in the thread, from 1, which `post3` selects.
    pub number: u32,
    pub created_at: crate::time::UnixTime,
    /// When its writer last replaced its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amended_at: Option<crate::time::UnixTime>,
    /// The side it came from; none for a participant's post, from a space
    /// on neither side, which leaves whose turn it is as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<Side>,
    pub sender: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<ThreadSpace>,
    #[serde(flatten)]
    pub post: NewPost,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::files::SentFile>,
    /// The entities its text names and the places in code it points at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<crate::references::Reference>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<crate::edits::EditDiff>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_chat: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forwarded_to: Option<Holder>,
    /// The parties it brought into the thread as participants, its text
    /// the note that says why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invited: Vec<Holder>,
    /// The parties' reactions, in the order they gave them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<PostReaction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert: Option<crate::alerts::MarkedAlert>,
}

impl Post {
    pub fn author(&self) -> String {
        match (&self.space, self.sender) {
            (Some(space), _) => space.label(),
            (None, Sender::User) => "the user".into(),
            (None, Sender::Shoal | Sender::Space) => "Shoal".into(),
        }
    }

    pub fn speaks(&self) -> bool {
        self.forwarded_to.is_none()
    }

    /// The places in code it points at.
    pub fn code(&self) -> impl Iterator<Item = &crate::code::CodeRef> {
        self.references
            .iter()
            .filter_map(crate::references::Reference::code)
    }

    /// The entities its text references.
    pub fn mentions(&self) -> impl Iterator<Item = &crate::references::Mention> {
        self.references
            .iter()
            .filter_map(crate::references::Reference::mention)
    }

    /// Its text with each entity reference in plain text.
    pub fn rendered_text(&self) -> String {
        crate::references::rendered(&self.post.text, &self.references)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadStatus {
    Working,
    Queued,
    Waiting,
    Resolved(OutcomeKind),
}

impl fmt::Display for ThreadStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Working => f.write_str("working"),
            Self::Queued => f.write_str("queued"),
            Self::Waiting => f.write_str("waiting"),
            Self::Resolved(outcome) => outcome.fmt(f),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Resolving {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<OutcomeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<ThreadNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
}

impl Resolving {
    pub fn has_data(&self) -> bool {
        self.of.is_some() || self.reason.is_some() || self.issue.is_some()
    }
}

/// Without text or code a thread opens empty; with code alone its opening
/// post is its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadOpening {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub code: Vec<crate::code::NewCodeRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<crate::reviews::Severity>,
}

impl ThreadOpening {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn post_text(&self) -> Option<&str> {
        match (&self.body, self.code.is_empty()) {
            (Some(body), _) => Some(body),
            (None, false) => Some(&self.name),
            (None, true) => None,
        }
    }

    /// [`Self::post_text`], to change.
    pub fn post_text_mut(&mut self) -> Option<&mut String> {
        match (&mut self.body, self.code.is_empty()) {
            (Some(body), _) => Some(body),
            (None, false) => Some(&mut self.name),
            (None, true) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<crate::reviews::Severity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<crate::reviews::ReviewId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reviewer: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Resolution {
    #[serde(flatten)]
    pub outcome: Outcome,
    pub by: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_space: Option<SpaceId>,
    pub resolved_at: crate::time::UnixTime,
}

/// An outcome a finding's holder proposed, and the post whose surface asks
/// the reviewer to agree to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Settling {
    #[serde(flatten)]
    pub outcome: Disputed,
    pub post: i64,
}

/// An outcome that disputes a reviewer's finding: its claim is wrong, or
/// holds but the code stays or other work fixes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum Disputed {
    FalsePositive {
        reason: String,
    },
    WontFix {
        reason: String,
    },
    Deferred {
        issue: String,
    },
    Withdrawn {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

impl Disputed {
    /// `outcome` when it disputes a finding.
    pub fn of(outcome: &Outcome) -> Option<Self> {
        match outcome.clone() {
            Outcome::FalsePositive { reason } => Some(Self::FalsePositive { reason }),
            Outcome::WontFix { reason } => Some(Self::WontFix { reason }),
            Outcome::Deferred { issue } => Some(Self::Deferred { issue }),
            Outcome::Withdrawn { reason } => Some(Self::Withdrawn { reason }),
            Outcome::Answered
            | Outcome::Done
            | Outcome::Fixed
            | Outcome::Duplicate { .. }
            | Outcome::Closed { .. }
            | Outcome::Dismissed { .. } => None,
        }
    }

    /// The outcome that resolves the finding once agreed.
    pub fn outcome(&self) -> Outcome {
        match self.clone() {
            Self::FalsePositive { reason } => Outcome::FalsePositive { reason },
            Self::WontFix { reason } => Outcome::WontFix { reason },
            Self::Deferred { issue } => Outcome::Deferred { issue },
            Self::Withdrawn { reason } => Outcome::Withdrawn { reason },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Thread {
    /// Its record's ID, which outlasts a change of its number.
    pub id: i64,
    /// Its number as its reader names it: the reader's own while the
    /// reader's space numbers it, else its canonical number.
    #[serde(flatten, serialize_with = "crate::item_numbers::as_thread::serialize")]
    #[schemars(schema_with = "crate::item_numbers::as_thread::schema")]
    pub number: ItemNumber,
    /// The number each space that takes part in it gives it, the canonical
    /// one first: the number of the space it was opened in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<PartyNumber>,
    pub space_id: SpaceId,
    pub space: SpaceName,
    pub kind: ThreadKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<Finding>,
    pub name: String,
    pub opener: Sender,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opener_space: Option<ThreadSpace>,
    pub holder: Holder,
    pub created_at: crate::time::UnixTime,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub posts: Vec<Post>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Resolution>,
    /// The outcome its holder proposed for a reviewer's blocker, which
    /// waits for the reviewer's or the user's agreement; the thread stays
    /// open until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settling: Option<Settling>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub working: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<crate::edits::EditEntry>,
    /// What keeps it whatever its holders, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<ThreadHold>,
}

/// A hold that keeps a thread whatever its holders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadHold {
    #[serde(flatten)]
    pub keeper: ThreadKeeper,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub created_at: crate::time::UnixTime,
}

/// Who holds a thread: the user, a space, or a review of a workspace,
/// which holds the threads of its findings while it exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum ThreadKeeper {
    User,
    Space {
        space: ThreadSpace,
    },
    Review {
        review: crate::reviews::ReviewId,
        workspace: ThreadSpace,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PartyNumber {
    pub space_id: SpaceId,
    #[serde(flatten, serialize_with = "crate::item_numbers::as_thread::serialize")]
    #[schemars(schema_with = "crate::item_numbers::as_thread::schema")]
    pub number: ItemNumber,
}

impl Thread {
    pub fn number_of(&self, space: &SpaceId) -> Option<ItemNumber> {
        (self.numbers.iter())
            .find(|party| party.space_id == *space)
            .map(|party| party.number)
    }

    /// Its canonical number: the one of the space it was opened in.
    pub fn canonical(&self) -> ItemNumber {
        self.numbers
            .first()
            .map_or(self.number, |party| party.number)
    }

    /// It as the space `reader` reads it, none for the user: numbered as
    /// that space numbers it, else canonically.
    pub fn read_by(mut self, reader: Option<&SpaceId>) -> Self {
        self.number =
            (reader.and_then(|reader| self.number_of(reader))).unwrap_or_else(|| self.canonical());
        self
    }

    /// It with the entities its posts reference numbered as `reader`
    /// numbers them, from their whole selectors.
    pub fn mentions_read_by(mut self, reader: &shoal_selectors::Reader) -> Self {
        for post in &mut self.posts {
            let references = std::mem::take(&mut post.references);
            post.references = crate::references::read_by(references, reader);
        }
        self
    }

    pub fn files_kept_on(&mut self, machine: &str) {
        for file in self.posts.iter_mut().flat_map(|post| &mut post.files) {
            file.copy.kept_on(machine);
        }
    }

    pub fn is_open(&self) -> bool {
        self.resolution.is_none()
    }

    /// The side whose turn it is to post: the other side of its last post
    /// that speaks from a side, while it is open; none before its first
    /// such post, or while it holds its posts, which have reached nobody.
    pub fn awaits(&self) -> Option<Side> {
        if !self.is_open() || self.held {
            return None;
        }
        Some(self.last_turn()?.side?.other())
    }

    pub fn replies_to(&self, id: i64) -> Option<impl Iterator<Item = &Post>> {
        let side = self.posts.iter().find(|post| post.id == id)?.side;
        Some((self.posts.iter()).filter(move |post| {
            post.id > id && post.speaks() && post.side.is_some() && post.side != side
        }))
    }

    pub fn status(&self) -> ThreadStatus {
        match (&self.resolution, self.awaits()) {
            (Some(resolution), _) => ThreadStatus::Resolved(resolution.outcome.kind()),
            (None, _) if self.working => ThreadStatus::Working,
            (None, Some(Side::Holder)) => ThreadStatus::Queued,
            (None, Some(Side::Opener) | None) => ThreadStatus::Waiting,
        }
    }

    pub fn opener_id(&self) -> Option<&SpaceId> {
        self.opener_space.as_ref().map(|opener| &opener.id)
    }

    pub fn opened_by(&self, party: &SpaceId) -> bool {
        match self.opener {
            Sender::User => party.is_root(),
            Sender::Space => self.opener_id() == Some(party),
            Sender::Shoal => false,
        }
    }

    pub fn has_party(&self, space: &SpaceId) -> bool {
        self.space_id == *space
            || self.opener_id() == Some(space)
            || self
                .holder
                .space()
                .is_some_and(|holder| holder.id == *space)
            || self.number_of(space).is_some()
    }

    pub fn is_waiting(&self) -> bool {
        self.awaits() == Some(Side::Holder)
    }

    pub fn waits_for_user(&self) -> bool {
        match self.awaits() {
            Some(Side::Holder) => self.holder == Holder::User,
            Some(Side::Opener) => self.opener == Sender::User,
            None => false,
        }
    }

    pub fn party(&self, side: Side) -> String {
        match (side, self.opener) {
            (Side::Holder, _) => self.holder.label(),
            (Side::Opener, Sender::User) => "the user".into(),
            (Side::Opener, Sender::Shoal) => "Shoal".into(),
            (Side::Opener, Sender::Space) => match &self.opener_space {
                Some(opener) if opener.id != self.space_id => opener.label(),
                _ => self.space.to_string(),
            },
        }
    }

    pub fn one_line(&self) -> String {
        self.name.replace(['\n', '\t'], " ")
    }

    pub fn offer_to(&self, side: Side) -> Option<&Post> {
        self.surface_from(side.other())
    }

    pub fn surface_from(&self, side: Side) -> Option<&Post> {
        (self.posts.iter().rev()).find(|post| post.side == Some(side) && post.post.ui.is_some())
    }

    pub fn post_number(&self, id: i64) -> Option<usize> {
        let speaking = self.posts.iter().filter(|post| post.speaks());
        (1..)
            .zip(speaking)
            .find_map(|(number, post)| (post.id == id).then_some(number))
    }

    pub fn interaction_lines(&self, post: &Post) -> Vec<String> {
        let layout = post.post.ui.iter().flat_map(Surface::layout_lines);
        let answer = post
            .post
            .answer
            .iter()
            .map(|answer| self.answer_line(answer));
        layout
            .chain(self.action_lines(post))
            .chain(answer)
            .collect()
    }

    pub fn shown_lines(&self, post: &Post) -> Vec<String> {
        let layout = post.post.ui.iter().flat_map(Surface::layout_lines);
        let answer = post
            .post
            .answer
            .iter()
            .map(|answer| self.answer_line(answer));
        layout.chain(answer).collect()
    }

    pub fn action_lines(&self, post: &Post) -> Vec<String> {
        let current = (post.side.and_then(|side| self.surface_from(side)))
            .is_some_and(|latest| latest.id == post.id);
        match (&post.post.ui, current) {
            (Some(ui), true) => ui.action_lines(&format!("shoal send {}", self.number.thread())),
            _ => Vec::new(),
        }
    }

    fn answer_line(&self, answer: &Answer) -> String {
        let post = (answer.post.and_then(|id| self.post_number(id)))
            .map_or(String::new(), |number| format!(" on #{number}"));
        let values: Vec<String> = (answer.values.iter())
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        match &values[..] {
            [] => format!("Answered{post}: {}", answer.action),
            values => format!(
                "Answered{post}: {} with {}",
                answer.action,
                values.join(", ")
            ),
        }
    }

    pub fn about(&self) -> Option<&crate::code::CodeRef> {
        self.posts.first()?.code().next()
    }

    pub fn finding_line(&self) -> String {
        let severity = (self.finding.and_then(|finding| finding.severity))
            .map_or(String::new(), |severity| format!(" {severity}"));
        let place = (self.about()).map_or(String::new(), |code| format!(" at {}", code.place()));
        format!(
            "{}{severity}{place}: {}",
            self.number.thread(),
            self.one_line()
        )
    }

    pub fn last_post(&self) -> Option<&Post> {
        self.posts.iter().rev().find(|post| post.speaks())
    }

    pub fn last_turn(&self) -> Option<&Post> {
        (self.posts.iter().rev()).find(|post| post.speaks() && post.side.is_some())
    }

    /// The notice is cut to the length of other alerts, so a batch of them
    /// still fits one response.
    pub fn notice(&self) -> String {
        let said = self.last_post().map(Post::rendered_text);
        self.notice_saying(&said.unwrap_or_default())
    }

    /// [`Self::notice`], with `said` as its last post's text.
    pub fn notice_saying(&self, said: &str) -> String {
        let number = self.number.thread();
        let mut text = format!("thread {number} ({})", self.one_line());
        if let Some(post) = self.last_post() {
            text.push_str(&format!(": {}", said.replace(['\n', '\t'], " ")));
            if let Some(recommendation) = (post.post.ui.as_ref()).and_then(Surface::recommendation)
            {
                text.push_str(&format!(" Recommended: {recommendation}"));
            }
        }
        text.push_str(&format!(" (reply with shoal send {number})"));
        shoal_text::cut_bytes(text, crate::validate::MAX_MESSAGE_LEN)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Listing {
    pub threads: Vec<Thread>,
    pub omitted: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ThreadNumber {
    Full(ItemNumber),
    Own(u32),
}

impl ThreadNumber {
    pub fn resolve(self, own: Option<SpaceNumber>) -> Result<ItemNumber> {
        match self {
            Self::Full(number) => Ok(number),
            Self::Own(item) => ItemKind::Thread.resolve(None, item, own),
        }
    }
}

impl fmt::Display for ThreadNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Full(number) => number.thread().fmt(f),
            Self::Own(item) => ItemKind::Thread.named(None, *item).fmt(f),
        }
    }
}

impl FromStr for ThreadNumber {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        Ok(match ItemKind::Thread.parse(text)? {
            (Some(space), item) => Self::Full(ItemNumber { space, item }),
            (None, item) => Self::Own(item),
        })
    }
}

#[cfg(test)]
mod tests;
