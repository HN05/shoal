//! The wire format of the link between a member and the hub. `docs/design/hub.md`
//! says what the link does and why it is sealed.
//!
//! The member opens the link with a [`Hello`] in a JSON request; then each
//! side sends [`Frame`]s, in MessagePack as `crate::encoding` writes it, one
//! per binary WebSocket message or length-prefixed frame. A frame's first
//! byte says how its MessagePack follows: 0 as it is, 1 compressed with zstd
//! against the dictionary built into the binary. The hub answers a
//! hello with a [`Frame::Challenge`] or a [`Frame::Refused`], and a checked
//! [`Frame::Proof`] with a [`Frame::Welcome`]. Both sides sign the
//! [`Transcript`] of the handshake. A joiner's proof also carries the
//! HMAC-SHA256 of what it signs, keyed with its pairing code's text. A
//! refusal sent before the link is sealed goes as JSON text, which a member
//! of any release reads.
//!
//! From the proof on, every frame is sealed: encrypted with
//! ChaCha20-Poly1305, its tag after it, and numbered from 0 in each
//! direction on its channel, which is 0 for every frame. Its 12-byte nonce
//! is the channel's number in 4 bytes, then the frame's in 8, each
//! big-endian. HKDF-SHA256 derives its key from the X25519 shared secret,
//! with the member's nonce then the hub's as salt and [`MEMBER_TO_HUB`] or
//! [`HUB_TO_MEMBER`] as info.
//!
//! After the welcome, each side's sealed frames carry a byte stream, of at
//! most 64 KiB per frame, which yamux multiplexes. Each [`Call`] goes on a
//! yamux stream its caller opens, followed on the same stream by its
//! [`Reply`] and, for a streaming call, the answer's bytes; a duplex
//! call's bytes from the caller follow the call. Inside a yamux stream,
//! each frame is its length in 4 bytes, big-endian, then a byte that says
//! what it is, 0 a message, 1 a chunk of a stream's bytes or 2 the end of
//! what one side writes, with 0x80 set when its bytes are compressed with
//! zstd against the dictionary built into the binary, then its bytes. A
//! message is the MessagePack of a call or reply, as `crate::encoding`
//! writes it, and an end holds why its writer failed, if it did. Byte
//! fields go as MessagePack binary, through `serde_bytes`.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    bid_ids::BidId,
    member_ids::{MemberId, MemberNumber},
    move_tickets::MoveTicket,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_states::states;

use crate::{
    approvals::action::{ActionDecision, ActionProposal},
    space_names::SpaceSelector,
    time::UnixTime,
};

use super::{
    ExchangeKey, Mac, Nonce, Overview, PublicKey, Signature,
    alerts::{AlertNumbering, AlertsReport},
    availability::{Classified, Description},
    directory::{Directory, Report},
    notices::{Notice, NoticeId},
    numbering::Numbering,
    pairing::Pairing,
    routing::{Answered, Delivery, Expired, Forwarded, Queued, Told},
    sharing::{Copies, Edits},
};

/// The info that derives the key of frames the member sends.
pub const MEMBER_TO_HUB: &[u8] = b"shoal hub link: member to hub";
/// The info that derives the key of frames the hub sends.
pub const HUB_TO_MEMBER: &[u8] = b"shoal hub link: hub to member";

pub const PATH: &str = "/hub";

/// How long a side waits without a frame from the other before it takes the
/// link for lost; each side calls [`Call::Ping`] at a third of it.
pub const SILENCE: std::time::Duration = std::time::Duration::from_secs(90);

/// The method of a request that opens a link on the daemon's socket. The hub
/// reads the hello it carries only after checking the request's protocol, so
/// it can refuse a member of another release, whose hello it may not read.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    HubLink(serde_json::Value),
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Hello {
    pub version: String,
    /// What the hub signs to prove its key.
    pub nonce: Nonce,
    /// The member's ephemeral X25519 key, which seals the link.
    pub exchange: ExchangeKey,
    /// The installation the member runs as, which tells a reconnection of
    /// it from another one holding a copy of its credential, such as a
    /// cloned state directory.
    pub instance: String,
    pub updates: Updates,
    pub intent: Intent,
}

states! {
    Updates {
        Follows => "follows",
        Homebrew => "homebrew",
        Manual => "manual",
    }
}

impl Hello {
    /// The fields of what the member claims, in the order the transcript
    /// signs them: its version, installation, how it updates, nonce and
    /// exchange key, then
    /// its intent, a joiner's name and key, or the member it
    /// connects as.
    fn claim(&self) -> Vec<Vec<u8>> {
        let mut fields = vec![
            self.version.as_bytes().to_vec(),
            self.instance.as_bytes().to_vec(),
            self.updates.as_str().as_bytes().to_vec(),
            self.nonce.as_bytes().to_vec(),
            self.exchange.as_bytes().to_vec(),
        ];
        match &self.intent {
            Intent::Join(Joining { name, key }) => fields.extend([
                b"join".to_vec(),
                name.as_bytes().to_vec(),
                key.as_bytes().to_vec(),
            ]),
            Intent::Connect { member } => {
                fields.extend([b"connect".to_vec(), member.as_str().as_bytes().to_vec()])
            }
        }
        fields
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Join(Joining),
    Connect { member: MemberId },
}

/// A new machine: its name, and the key it holds. Over the
/// listener its proof also proves a pairing code; through the daemon's
/// socket, whose callers act as the user already, it needs none.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Joining {
    pub name: String,
    pub key: PublicKey,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Frame {
    /// The hub's key, its nonce and ephemeral key, and its signature of the
    /// transcript they complete.
    Challenge {
        key: PublicKey,
        nonce: Nonce,
        exchange: ExchangeKey,
        signature: Signature,
    },
    /// The member's signature of the transcript, and a joiner's proof of
    /// its pairing code.
    Proof {
        signature: Signature,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<Mac>,
    },
    /// The hub took the member, under the ID `member`; `hub` is the hub's
    /// own machine's.
    Welcome {
        member: MemberId,
        number: MemberNumber,
        name: String,
        hub: MemberId,
    },
    /// The hub refused the link, which it then closes. Its spelling stays,
    /// so a member of another release reads it.
    Refused(Refusal),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    pub reason: RefusalReason,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<HubVersion>,
    /// What a member refused for its version signs in its
    /// [`RefusalProof`], with a refusal of a member the hub recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<Nonce>,
}

/// A member's answer to the hub's refusal of its version: its signature,
/// with the key it paired with, over the refusal's challenge. It proves to
/// the hub that the member is there, though the hub takes no link of
/// another release. It goes as JSON text, which a hub of any release reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RefusalProof {
    pub signature: Signature,
}

impl RefusalProof {
    /// What the member signs: its role, then the `member` it connects as,
    /// the `version` and `nonce` of its hello, and the hub's `challenge`,
    /// so the signature serves that refusal alone.
    pub fn signed(member: &MemberId, version: &str, nonce: &Nonce, challenge: &Nonce) -> Vec<u8> {
        let mut bytes = b"shoal hub link: refused member\n".to_vec();
        let fields = [
            member.as_str().as_bytes(),
            version.as_bytes(),
            nonce.as_bytes(),
            challenge.as_bytes(),
        ];
        for field in fields {
            bytes.extend_from_slice(&(field.len() as u32).to_be_bytes());
            bytes.extend_from_slice(field);
        }
        bytes
    }
}

/// The hub's Shoal version, signed with its key over the member's nonce, so
/// a member that checks it with the key it paired with follows it although
/// the refusal that carries it comes before the link is sealed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HubVersion {
    pub version: String,
    /// The version of the state the hub's release writes, the sum of its
    /// schemas' versions, so a member whose state a newer release migrated
    /// past it never installs it.
    pub schema: i64,
    pub key: PublicKey,
    pub signature: Signature,
}

impl HubVersion {
    /// What the hub signs: its role, then `version`, `schema` and the
    /// `nonce` of the member's hello, so the signature serves that hello
    /// alone.
    pub fn signed(version: &str, schema: i64, nonce: &Nonce) -> Vec<u8> {
        signed_fields(b"version", version, schema, nonce.as_bytes())
    }

    /// What the hub signs in a rollout's stage notice to `member`: the
    /// role, then `version`, `schema` and the member, so the notice serves
    /// that member alone.
    pub fn staged(version: &str, schema: i64, member: &MemberId) -> Vec<u8> {
        signed_fields(b"stage", version, schema, member.as_str().as_bytes())
    }
}

/// The bytes the hub signs for its `role`: `version`, `schema` and what
/// binds them to one member, each with its length.
fn signed_fields(role: &[u8], version: &str, schema: i64, bound: &[u8]) -> Vec<u8> {
    let mut bytes = b"shoal hub link: ".to_vec();
    bytes.extend_from_slice(role);
    bytes.push(b'\n');
    let schema = schema.to_be_bytes();
    for field in [version.as_bytes(), &schema, bound] {
        bytes.extend_from_slice(&(field.len() as u32).to_be_bytes());
        bytes.extend_from_slice(field);
    }
    bytes
}

states! {
    RefusalReason {
        Version => "version",
        Revoked => "revoked",
        Duplicate => "duplicate",
        Code => "code",
        Proof => "proof",
        Name => "name",
        NotHub => "not_hub",
        Restarting => "restarting",
    }
}

/// A request one side sends the other once the link is open. Calls from a
/// member act as the user: a machine refuses its scoped callers before it
/// sends one, except a request it forwards, which names who it vouches for.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Call {
    /// A new pairing code. Answered with [`Reply::Pairing`].
    Pair,
    /// The listener and the members. Answered with [`Reply::Members`].
    Members,
    /// Revoke the member `member` names by ID or name. Answered with
    /// [`Reply::Revoked`].
    Revoke { member: String },
    /// A machine's request of the clients and devices the hub keeps, which
    /// the machine checked its caller for. Answered with [`Reply::Devices`].
    Devices { keeping: crate::devices::Keeping },
    /// The hub's call to each connected machine: the devices that went,
    /// whose connections there close. Answered with [`Reply::Delivered`].
    DevicesRevoked {
        devices: Vec<shoal_ids::device_ids::DeviceId>,
    },
    /// Rename the member `member` names by ID or name to `name`. Answered
    /// with [`Reply::Renamed`].
    Rename { member: String, name: String },
    /// The hub's call to the machine it renamed, as `member`, to `name`.
    /// `revision` grows with each name the hub sends, so the machine keeps
    /// the newest its link brought, however late an older call finishes.
    /// Answered with [`Reply::Delivered`].
    Named {
        member: MemberId,
        name: String,
        revision: u64,
    },
    /// Revoke the caller's own credential. Answered with [`Reply::Left`].
    Leave,
    /// Roll the latest release out to the hub's machines, or exactly
    /// `version`. Answered with [`Reply::Updated`] once the hub recorded
    /// the rollout.
    Update {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// A machine's report of its spaces, repositories, held numbers,
    /// removed spaces it keeps, capacity and power. Answered with
    /// [`Reply::Reported`] and the numbers the hub keeps for the machine.
    Report {
        report: Report,
        notice_floor: u64,
        deferred: super::notices::Deferred,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        reserved: Vec<SpaceNumber>,
        #[serde(
            default,
            skip_serializing_if = "super::directory::KeptRemoved::is_empty"
        )]
        kept: super::directory::KeptRemoved,
        /// The spaces the machine had as it read `kept`, in the same read,
        /// so each space it claimed is among them or `kept`'s records.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        present: Vec<SpaceId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capacity: Option<crate::placement::snapshot::Capacity>,
        /// The medians of its runs, which replace what the hub had for it;
        /// none when they are as it last reported them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        medians: Option<crate::placement::speeds::Medians>,
        /// Every repository it registers, which replaces what the hub had
        /// for it; none when they are as it last reported them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repositories: Option<Vec<super::directory::RegisteredRepository>>,
        /// Its worktrees; none when they are as it last reported them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktrees: Option<super::worktrees::WorktreesReport>,
        /// When the machine sent it, by its own clock, which the hub
        /// carries the report's times over to its own by.
        sent_at: UnixTime,
        /// The revision of the hub's answer to the machine's latest report
        /// that the machine heard back from before it wrote this one; none
        /// before its first answer.
        heard: Option<super::numbering::Revision>,
    },
    /// Why a machine could not give the hub its capacity, apart from the
    /// report that would carry it, so the reason reaches the hub when that
    /// report cannot be built. Answered with [`Reply::Delivered`].
    Unreported {
        unreported: super::placement::Unreported,
    },
    /// A machine's report of the alerts it keeps and the alert numbers it
    /// holds. Answered with [`Reply::AlertsReported`] and the numbers the
    /// hub keeps for the machine.
    ReportAlerts { report: AlertsReport },
    /// The other machines' alerts to the user, which the hub writes on the
    /// call's stream as
    /// [`AlertCopies`](super::alerts::AlertCopies) messages, each its
    /// length in 4 bytes, big-endian, then its MessagePack: every one at
    /// once, then each change as it comes, until the link closes. Answered
    /// with [`Reply::Streaming`].
    FollowAlerts,
    /// The open issues and PRs of the repository whose origin is `origin`,
    /// which the hub's own machine reads while any member follows them and
    /// writes on the call's stream as
    /// [`OpenItems`](crate::open_items::OpenItems) messages, framed as
    /// [`Call::FollowAlerts`]'s are: the last read at
    /// once, then each change, until the member closes the stream. Answered
    /// with [`Reply::Streaming`].
    FollowOpenItems { origin: String },
    /// What a machine follows and polls of the shared polls, which
    /// replaces what it announced before. Answered with
    /// [`Reply::Delivered`].
    ReportPolls { report: super::polls::PollsReport },
    /// A read a machine made of an item, which the hub passes to the
    /// machines that follow the item or poll its forge. Answered with
    /// [`Reply::Delivered`].
    SharePoll { read: super::polls::SharedRead },
    /// The shared polls, which the hub writes on the call's stream as
    /// [`PollNews`](super::polls::PollNews) messages, framed as
    /// [`Call::FollowAlerts`]'s are: every machine's polls at once, then
    /// each change and each read the member takes, until the link closes.
    /// Answered with [`Reply::Streaming`].
    FollowPolls,
    /// What a machine reports of its upstream limits, which replaces what
    /// it reported before. Answered with [`Reply::Delivered`].
    ReportLimits {
        report: super::upstream_limits::LimitsReport,
    },
    /// The other machines' upstream limits, which the hub writes on the
    /// call's stream as
    /// [`LimitNews`](super::upstream_limits::LimitNews) messages, framed as
    /// [`Call::FollowAlerts`]'s are: every machine's report at once, then
    /// each change, until the link closes. Answered with
    /// [`Reply::Streaming`].
    FollowLimits,
    /// The caller's state records, for the hub's replica. The hub first
    /// writes, framed as [`Call::FollowAlerts`]'s messages are, the
    /// `Option<`[`Cursor`](crate::subscriptions::cursors::Cursor)`>` through
    /// which it holds the caller's records. The caller then writes
    /// [`Delivery`](crate::subscriptions::catch_up::Delivery) messages: the
    /// batches of its view after that cursor, or a snapshot, then each later
    /// batch. The hub ends the stream with an error at a delivery that does
    /// not continue what it holds. Answered with [`Reply::Streaming`].
    PushRecords,
    /// Follow the state records of the machines the hub serves, other than
    /// the caller's. The caller writes
    /// [`CatchUp`](crate::subscriptions::catch_up::CatchUp) messages,
    /// framed as [`Call::FollowAlerts`]'s messages are. The hub writes
    /// [`RecordNews`](crate::subscriptions::catch_up::RecordNews): a listing
    /// of the machines first and whenever they or their reach change, a
    /// delivery answering each catch-up of a listed machine, or that the
    /// hub cannot read the machine's records, and later batches of that
    /// machine's changes. Answered with
    /// [`Reply::Streaming`].
    FollowRecords,
    /// What the caller did to the alerts to the user that the machine
    /// `machine` keeps, which the hub's copies take at once and the hub
    /// passes on to that machine, now or once its next report carries it.
    /// Answered with [`Reply::Delivered`].
    MarkAlerts {
        machine: MemberId,
        marks: super::alerts::AlertMarks,
    },
    /// The hub's call to the machine that keeps alerts to the user another
    /// machine read or cleared, which it reads or deletes. Answered with
    /// [`Reply::Delivered`].
    AlertsMarked { marks: super::alerts::AlertMarks },
    /// What a machine says of itself, when its link opens and when its
    /// setting changes. Answered with [`Reply::Availability`].
    Describe { description: Description },
    /// The hub's call to a machine whose availability changed. Answered
    /// with [`Reply::Delivered`].
    Availability { availability: Classified },
    /// The latest package of `space`, which a machine built at `built_at`
    /// and writes up the call's duplex stream, for the hub to keep in
    /// place of the one before. `start` is the start its agent would make,
    /// which places a takeover, with the rank of its work.
    /// The hub ends its side of the stream once it kept the package whole,
    /// with an error when it did not. Answered with [`Reply::Streaming`].
    Keep {
        space: SpaceId,
        built_at: UnixTime,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<super::packages::PackageStart>,
    },
    /// A machine's notice that it goes dark now, as it sleeps or shuts
    /// down, sent before any package it sends for that, with the spaces
    /// whose kept packages lack changes. Answered with [`Reply::Delivered`].
    GoingDark {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        lagging: Vec<super::dark::Lagging>,
        /// The spaces that had something to do before its shutdown stopped
        /// their agents, which its later reports no longer show.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        busy: Vec<SpaceId>,
        /// When the machine sent it, by its own clock, which the hub
        /// carries the lags' times over to its own by.
        sent_at: UnixTime,
    },
    /// A daemon's notice that it restarts now, as onto an update or by
    /// `shoal daemon restart`: a machine's to the hub, whose link's end then
    /// counts as silence, and the hub's to each machine. Answered with
    /// [`Reply::Delivered`].
    Restarting,
    /// The hub's notice to a machine that its rollout stages `release`,
    /// whose signature binds it to that machine. The machine stages it and
    /// reports with [`Call::Staged`]. Answered with [`Reply::Delivered`].
    Stage { release: HubVersion },
    /// The hub's notice to a machine that the rollout to `version` ended
    /// without a switch. Answered with [`Reply::Delivered`].
    StageCancelled { version: String },
    /// The hub's notice to a machine, just before it restarts onto the
    /// rollout's release `version`, that the machine switches to the copy it
    /// staged. Answered with [`Reply::Delivered`].
    Switch { version: String },
    /// A machine's report of where it stands with the rollout to `version`.
    /// Answered with [`Reply::Delivered`].
    Staged {
        version: String,
        stage: super::rollouts::Stage,
    },
    /// A sleeping or shutting-down machine's CI jobs that it cut off and
    /// recorded to rerun, which the hub keeps and reruns once their runs
    /// finish, in place of that machine, which forgets them. Answered with
    /// [`Reply::Delivered`].
    CutOff {
        jobs: Vec<super::reruns::CutOffJob>,
        /// When the machine sent it, by its own clock, which the hub
        /// carries the jobs' times over to its own by.
        sent_at: UnixTime,
    },
    /// The hub's call to a machine to rerun `job` as the user, which a
    /// machine that cut it off handed the hub. Answered with
    /// [`Reply::CutOffRerun`].
    RerunCutOff { job: super::reruns::CutOffJob },
    /// A job that Shoal cut off runs again. A machine that reran its own
    /// tells the hub, and the hub tells the other connected machines, so each
    /// reports it to its spaces that follow the job's run, PR or branch.
    /// Answered with [`Reply::Delivered`].
    JobReran { job: super::reruns::RerunJob },
    /// The package the hub keeps of the space `space`, whose machine is
    /// offline, which the caller would take the space over from; none
    /// without one, or while that machine is connected. Answered with
    /// [`Reply::Kept`].
    Kept { space: SpaceId },
    /// The spaces the hub lists under the calling machine whose packages
    /// it keeps none of. Answered with [`Reply::PackagesLacking`].
    PackagesLacking,
    /// The bytes of the package [`Call::Kept`] names, which the hub writes
    /// on the call's stream while the space's machine stays offline.
    /// Answered with [`Reply::Streaming`].
    Fetch { space: SpaceId },
    /// The hub's call to a machine whose link opened, naming a space
    /// another machine took over from it meanwhile, which it ends here.
    /// Answered with [`Reply::Retired`].
    Retire { space: SpaceId },
    /// The final package of `space` from a machine shutting down, written
    /// up the call's duplex stream as for [`Call::Keep`]. The hub places
    /// `start` among the other connected machines, and writes the
    /// placement on its side as an optional
    /// [`HandoverPlacement`](super::packages::HandoverPlacement) in JSON. It
    /// continues the space once the machine leaves it with
    /// [`Call::Release`]. Answered with [`Reply::Streaming`].
    HandOver {
        space: SpaceId,
        built_at: UnixTime,
        start: super::packages::PackageStart,
    },
    /// A shutting-down machine's word that it read where the hub sends the
    /// space `space` it handed over, and leaves it: only now does the hub
    /// continue the space there, so one whose machine gave up waiting
    /// stays. It names the hand-over whose placement it read, so the hub
    /// refuses a word that arrives after a later placement. Answered with
    /// [`Reply::Delivered`].
    Release {
        space: SpaceId,
        handover: super::packages::HandoverId,
    },
    /// A machine's word that the shutdown it handed its spaces over for was
    /// cancelled, so it stays: the hub has it retire the spaces taken over
    /// from it now, and those claimed later as each is. Answered with
    /// [`Reply::Delivered`].
    Stay,
    /// A machine's word that a move of its spaces ended with them still
    /// there, which kept any of them that another machine took over from
    /// retiring: the hub has it retire those now. Answered with
    /// [`Reply::Delivered`].
    MoveKept,
    /// A machine's question, once its link opens again, about the spaces
    /// `spaces` it released while the hub's answer never came. Answered
    /// with [`Reply::Unchosen`].
    Unconfirmed { spaces: Vec<SpaceId> },
    /// The hub's call to the machine its placement chose for the space
    /// `space`, which leaves the machine named `from` for `departure`: it
    /// continues the space from the package the hub keeps of it. Answered
    /// with [`Reply::Delivered`] once the space continues there. `claimed`
    /// says the machine claimed the space already, as an earlier call whose
    /// answer was lost began, so it answers once the space is prepared.
    /// Answered with [`Reply::NoRoom`] where the machine's bid won the space
    /// after it gave up the bid's room, and it has none now.
    Continue {
        space: SpaceId,
        from: String,
        departure: super::packages::Departure,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        claimed: bool,
    },
    /// The directory of every machine's spaces. Answered with
    /// [`Reply::Directory`].
    Directory,
    /// The directory's machines, the repositories each registers and the
    /// starts that wait in the pool, without the machines' spaces. Answered
    /// with [`Reply::Directory`].
    Repositories,
    /// The machine that owns the space `space`, if any: the machine other
    /// than the caller the hub hands it over to, else the one the directory
    /// lists it under, none while the caller claims it, with whether a move
    /// took it away from there.
    /// Answered with [`Reply::Owner`].
    Owner { space: SpaceId },
    /// The home of the worktree `worktree`, if any machine reported it.
    /// Answered with [`Reply::Worktree`].
    FindWorktree {
        worktree: crate::model::WorktreeSelector,
    },
    /// The hub's call to a machine whose replicas another machine's report
    /// changed, for a new report, whose answer names them. Answered with
    /// [`Reply::Delivered`].
    ReportAgain,
    /// Where a start of `request`, made on the calling machine, goes among
    /// the hub's machines, to the pool only where it is `poolable`; the hub
    /// takes the caller's machine as its own. Answered with
    /// [`Reply::Placed`], none where no machine can take it.
    Place {
        request: crate::placement::snapshot::Request,
        poolable: bool,
    },
    /// The modes a start of `request` whose caller picks its mode may run
    /// in on the hub's machines that fit it, so the caller picks before the
    /// start is placed. Answered with [`Reply::Modes`].
    OpenModes {
        request: crate::placement::snapshot::Request,
    },
    /// Keep `task` in the hub's pool, as the only record of its space,
    /// until a machine claims it: a new start, or one its claimer returns,
    /// in place of what the pool had of it while no other machine claims
    /// it. Answered with [`Reply::Pooled`] and the number the hub keeps for
    /// the space.
    Pool { task: Box<super::pool::PooledTask> },
    /// The ungranted pooled starts and CI jobs the calling machine takes,
    /// each with how many joined machines take it. Answered with
    /// [`Reply::Offers`].
    Offers,
    /// The calling machine's bid `bid` for the pooled task of `space`, which
    /// its admission holds room for now, with the capacity it measured as it
    /// bid and its seed delay for the task's repository. The hub grants the
    /// task to one bidder by its placement policy, so the answer may wait
    /// for the bids' window to close. A bid for a task the hub already
    /// granted the caller wins again. Answered with [`Reply::Bid`].
    Bid {
        bid: BidId,
        space: SpaceId,
        blocker_revision: u64,
        capacity: crate::placement::snapshot::Capacity,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed_delay: Option<crate::placement::snapshot::SeedDelay>,
    },
    /// The calling machine's question how its bid `bid` for `space` ended,
    /// whose answer it no longer waits for: the hub withdraws the bid where
    /// it granted the machine nothing, so the bid wins nothing later.
    /// Answered with [`Reply::Bid`].
    WithdrawBid {
        space: SpaceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bid: Option<BidId>,
    },
    /// The changes to the hub's pool, which the hub writes on the call's
    /// stream as [`PoolChanged`](super::pool::PoolChanged) messages,
    /// framed as [`Call::FollowAlerts`]'s are: one at once, then one after
    /// each change, until the link closes. Answered with
    /// [`Reply::Streaming`].
    FollowPool,
    /// The calling machine's word that it is done with the task it was
    /// granted, which the hub then drops: it `recorded` the task's space,
    /// whose number the hub keeps for it until it lists the space, or it
    /// refused the start and records nothing. Answered with
    /// [`Reply::Delivered`].
    ///
    /// `bid` names the grant's bid, as [`Grant::bid`](super::pool::Grant::bid)
    /// does, so a delayed word about an earlier grant changes no later one.
    Confirm {
        space: SpaceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bid: Option<BidId>,
        recorded: bool,
    },
    /// The calling machine's word that it sends the task of `space` to the
    /// pool no more, which drops the pool's receipt of its sends. Answered
    /// with [`Reply::Delivered`].
    Sent { space: SpaceId },
    /// The calling machine's report of the CI jobs a repository's forge
    /// lists as waiting, which the pool merges: it adds the jobs it lacks,
    /// takes over those the machine queued itself, and removes those the
    /// report leaves out. Answered with [`Reply::JobsMerged`].
    ReportJobs { report: Box<super::pool::JobReport> },
    /// The calling machine gives back the start or CI job of `space` that
    /// its bid `bid` won and that it has not started, which waits in the
    /// pool again with its space and number. Answered with
    /// [`Reply::Delivered`].
    Unclaim {
        space: SpaceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bid: Option<BidId>,
    },
    /// The calling machine's word that protection stopped a run of the CI
    /// job `bound` names, before it reruns the job: the pool gives the
    /// job's rerun that lower bound. Answered with [`Reply::Delivered`].
    JobStopped { bound: super::pool::JobLowerBound },
    /// The tasks granted to the calling machine that it has yet to
    /// confirm. Answered with [`Reply::Pool`].
    Grants,
    /// Every pooled task, granted or not. Answered with [`Reply::Pool`].
    PoolEntries,
    /// The hub's word to a machine that it granted it a pooled start or CI
    /// job to record now, as `shoal queue start` asked, and the CI job of
    /// `start_job` to start at once, whatever its limits. Answered with
    /// [`Reply::Delivered`] once the machine recorded its grants and that
    /// job started there.
    RecordGrants { start_job: Option<SpaceId> },
    /// A machine's claim of `space`, which it imports, so that its report
    /// of the space takes the ID over. A claim with a move's `ticket` is
    /// refused once that move's source settled it unclaimed. A takeover is
    /// refused once the space's machine is connected again. Answered with
    /// [`Reply::Claimed`] and the number the space keeps, if the hub lists
    /// it.
    Claim {
        space: SpaceId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<MoveTicket>,
        takeover_through: Option<u64>,
        last_issued_notice: u64,
    },
    /// A machine's claim of `space`, whose removal record it restores while
    /// the hub lists the space on a machine that reported it moved away, so
    /// that its report of the space takes the ID over. Refused while another
    /// machine runs the space or claims it. Answered with [`Reply::Claimed`].
    ClaimRestored { space: SpaceId },
    /// The source's settling of its move `ticket` of the space `space` to
    /// the machine `machine`, once it cannot learn from that machine
    /// whether the move arrived. Answered with [`Reply::Settled`]: whether
    /// that machine claimed the space or owns it; when it did not, its
    /// claims that carry the ticket are refused from then on.
    Settle {
        space: SpaceId,
        machine: MemberId,
        ticket: MoveTicket,
    },
    /// A request for a space the machine `machine` owns, which the hub
    /// passes to it, or answers itself for its own machine; a device's goes
    /// as the user's, whatever it vouches. Answered with
    /// [`Reply::Answered`], or while that machine is offline with
    /// [`Reply::Queued`] for a request that waits for it.
    Forward {
        machine: MemberId,
        request: Forwarded,
        delivery: Delivery,
    },
    /// A request for the space `space` names, as its caller named it, which
    /// the hub passes to the other machine its directory lists the space
    /// on, or for a removed space's record or files to the machine that
    /// keeps them. Answered with [`Reply::Answered`], which carries the
    /// hub's own answer for an offline machine's reported status or a
    /// refusal; with [`Reply::Queued`] for a request that waits for an
    /// offline machine; or with [`Reply::NoSpace`].
    Route {
        space: SpaceSelector,
        request: Forwarded,
    },
    /// The hub's call to the machine that owns a forwarded request's space.
    /// Answered with [`Reply::Answered`].
    Serve { request: Forwarded },
    /// A request for a space the machine `machine` owns, whose answer that
    /// machine's daemon writes as it goes, as following a session's does,
    /// on the call's stream; the hub passes it to that
    /// machine, or answers it itself for its own, and fails it at once
    /// while that machine is offline. A device's goes as the user's.
    /// Answered with [`Reply::Streaming`].
    Stream {
        machine: MemberId,
        request: Forwarded,
    },
    /// A request whose answer goes on, for the space `space` names, as its
    /// caller named it, which the hub passes to the machine it resolves as
    /// [`Call::Route`] does, answered on the call's stream. Answered with [`Reply::Streaming`], with [`Reply::Answered`]
    /// for a refusal the hub writes itself, or with [`Reply::NoSpace`].
    RouteStream {
        space: SpaceSelector,
        request: Forwarded,
    },
    /// The hub's call to the machine that owns a streamed request's space,
    /// which writes the answer on the call's stream. Answered with
    /// [`Reply::Streaming`].
    ServeStream { request: Forwarded },
    /// An event for the space `told.above` and those above it, which the
    /// hub passes to its machine, queuing it while that machine is
    /// offline. Answered with [`Reply::Delivered`] or [`Reply::Queued`].
    Tell { told: Told },
    /// Only the requester's machine may consume the approval. The hub must
    /// never queue this call for later delivery.
    ActionApproval {
        proposal: ActionProposal,
        origin: Option<crate::repository::OriginKey>,
    },
    /// A member waits for the hub to commit every recipient before it retires this notice.
    SubmitNotice {
        member: Option<MemberId>,
        number: Option<u64>,
        notice: Notice,
    },
    /// Only the hub sends a delivery. Its ID survives a lost answer on either link.
    DeliverNotice { id: NoticeId, notice: Notice },
    /// The hub's call to a machine whose queued request or event expired.
    /// Answered with [`Reply::Delivered`].
    Expired { expired: Expired },
    /// A request of an app's entries, which the hub answers from its own
    /// app store, writing the frames its socket would answer with on the
    /// call's stream. A write carries its bytes in `data`; one without
    /// them is only checked. Answered with [`Reply::Streaming`].
    App {
        method: crate::protocol::AppMethod,
        /// The device whose own entries it reads or changes, as the
        /// machine that sends it vouches.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<shoal_ids::device_ids::DeviceId>,
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[schemars(with = "Option<Vec<u8>>")]
        data: Option<Vec<u8>>,
    },
    /// A machine's `edits` of one kind of shared item, which the hub keeps
    /// as its copies where they change them and sends every other machine.
    /// Answered with [`Reply::Shared`]: the hub's copy of every item of
    /// that kind.
    Share { edits: Edits },
    /// The hub's call to a machine with the `copies` of one kind that
    /// changed since the hub last answered it. Answered with
    /// [`Reply::Delivered`].
    Shared { copies: Copies },
    /// A machine's request for what `command`, from its setting `setting`,
    /// prints on the machine `machine` names by ID or name, which the hub
    /// passes to that machine and records, never the value, or runs itself
    /// for its own. Answered with [`Reply::Value`], or with
    /// [`Reply::Unreachable`] while that machine is offline.
    Value {
        machine: String,
        setting: String,
        command: Vec<String>,
    },
    /// The hub's call to the machine a [`Call::Value`] names, which the
    /// machine named `requester` asked. Answered with [`Reply::Value`].
    RunValue {
        requester: String,
        setting: String,
        command: Vec<String>,
    },
    /// A call that only shows the other side that this one is there.
    /// Answered with [`Reply::Pong`].
    Ping,
}

impl Call {
    /// The space the call acts for: the one space it carries, that of the
    /// request it forwards, or the space an event is told above or a held
    /// request came from. A call about several spaces, or none, acts for
    /// none.
    pub fn acts_for(&self) -> Option<SpaceId> {
        match self {
            Self::Keep { space, .. }
            | Self::Kept { space }
            | Self::Fetch { space, .. }
            | Self::HandOver { space, .. }
            | Self::Release { space, .. }
            | Self::Continue { space, .. }
            | Self::Owner { space }
            | Self::Claim { space, .. }
            | Self::ClaimRestored { space }
            | Self::Bid { space, .. }
            | Self::Confirm { space, .. }
            | Self::Sent { space }
            | Self::Unclaim { space, .. }
            | Self::WithdrawBid { space, .. }
            | Self::Settle { space, .. } => Some(space.clone()),
            Self::Pool { task } => Some(task.space.clone()),
            Self::Forward { request, .. }
            | Self::Route { request, .. }
            | Self::RouteStream { request, .. }
            | Self::Serve { request }
            | Self::Stream { request, .. }
            | Self::ServeStream { request, .. } => request.acts_for(),
            Self::ActionApproval { proposal, .. } => Some(proposal.requester.clone()),
            Self::Tell { told } => Some(told.above.clone()),
            Self::SubmitNotice { notice, .. } | Self::DeliverNotice { notice, .. } => {
                Some(match notice {
                    Notice::Event { told, .. } => told.above.clone(),
                    Notice::Threads { opener, .. } => opener.clone(),
                })
            }
            Self::Expired { expired } => expired.from.clone(),
            Self::Pair
            | Self::Members
            | Self::Revoke { .. }
            | Self::Rename { .. }
            | Self::Named { .. }
            | Self::Leave
            | Self::Update { .. }
            | Self::Report { .. }
            | Self::Unreported { .. }
            | Self::ReportAlerts { .. }
            | Self::FollowAlerts { .. }
            | Self::FollowOpenItems { .. }
            | Self::ReportPolls { .. }
            | Self::SharePoll { .. }
            | Self::FollowPolls
            | Self::ReportLimits { .. }
            | Self::FollowLimits
            | Self::PushRecords
            | Self::FollowRecords
            | Self::MarkAlerts { .. }
            | Self::AlertsMarked { .. }
            | Self::Describe { .. }
            | Self::Availability { .. }
            | Self::GoingDark { .. }
            | Self::Restarting
            | Self::Stage { .. }
            | Self::StageCancelled { .. }
            | Self::Switch { .. }
            | Self::Staged { .. }
            | Self::CutOff { .. }
            | Self::RerunCutOff { .. }
            | Self::JobReran { .. }
            | Self::PackagesLacking
            | Self::Retire { .. }
            | Self::Stay
            | Self::MoveKept
            | Self::Unconfirmed { .. }
            | Self::Directory
            | Self::Repositories
            | Self::FindWorktree { .. }
            | Self::ReportAgain
            | Self::Place { .. }
            | Self::OpenModes { .. }
            | Self::ReportJobs { .. }
            | Self::JobStopped { .. }
            | Self::Offers
            | Self::FollowPool
            | Self::RecordGrants { .. }
            | Self::Grants
            | Self::PoolEntries
            | Self::App { .. }
            | Self::Devices { .. }
            | Self::DevicesRevoked { .. }
            | Self::Share { .. }
            | Self::Shared { .. }
            | Self::Value { .. }
            | Self::RunValue { .. }
            | Self::Ping => None,
        }
    }

    pub fn name(&self) -> String {
        let name = crate::protocol::name_of(serde_json::to_value(self));
        match self {
            Self::Forward { request, .. }
            | Self::Route { request, .. }
            | Self::RouteStream { request, .. }
            | Self::Serve { request }
            | Self::Stream { request, .. }
            | Self::ServeStream { request, .. } => {
                let forwarded = crate::protocol::name_of(Ok(request.method.clone()));
                format!("{name} {forwarded}")
            }
            _ => name,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    RetryNotice,
    PassNoticeUp(super::routing::Onward),
    Pairing(Pairing),
    Members(Overview),
    Revoked(super::Revoked),
    Devices(crate::devices::Kept),
    Renamed(super::Renamed),
    Left,
    Updated(super::HubUpdate),
    Reported(Numbering),
    AlertsReported(AlertNumbering),
    Availability(Classified),
    Directory(Directory),
    Owner(Option<super::directory::SpaceOwner>),
    Worktree(Option<super::worktrees::WorktreeHome>),
    Placed(Option<super::placement::Placing>),
    Modes(Vec<crate::placement::snapshot::Mode>),
    Claimed {
        number: Option<SpaceNumber>,
        notice_floor: u64,
    },
    Pooled(SpaceNumber),
    BlockerRepository {
        space: SpaceId,
        origin: String,
    },
    Offers(Vec<super::pool::Offer>),
    Bid(super::pool::BidOutcome),
    /// The machine did not take the space a [`Call::Continue`] names, which
    /// waits in the pool again.
    NoRoom,
    Pool(Vec<super::pool::PoolEntry>),
    JobsMerged(super::pool::MergedJobs),
    Settled(bool),
    Kept(Option<Box<super::packages::KeptPackage>>),
    PackagesLacking(Vec<SpaceId>),
    /// Whether the space a [`Call::Retire`] names went, or the machine no
    /// longer has it.
    Retired(bool),
    /// Those of the spaces a [`Call::Unconfirmed`] names that are still the
    /// machine's own, which the hub chose no other machine for.
    Unchosen(Vec<SpaceId>),
    Answered(Answered),
    ActionDecision(ActionDecision),
    /// The answer goes on after the reply, on the call's stream.
    Streaming,
    Queued(Queued),
    /// No machine but the caller's has the space a routed request names,
    /// so the caller answers it itself.
    NoSpace,
    Delivered,
    CutOffRerun(super::reruns::CutOffRerun),
    Shared(Copies),
    /// What a value's command printed, which never shows in what Shoal
    /// prints.
    Value(crate::config::value::Resolved),
    Unreachable {
        message: String,
    },
    Failed {
        message: String,
    },
    Pong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signer {
    Hub,
    Member,
}

/// What both sides of a link's handshake sent, which each signs: the
/// member's hello, with everything it claims, and the hub's nonce and
/// exchange key.
#[derive(Debug, Clone)]
pub struct Transcript {
    pub hello: Hello,
    pub hub_nonce: Nonce,
    pub hub_exchange: ExchangeKey,
}

impl Transcript {
    /// What `signer` signs to prove its key: its role, then the transcript,
    /// so that a signature serves only that side of that link, and covers
    /// who the member claims to be.
    pub fn signed(&self, signer: Signer) -> Vec<u8> {
        let role: &[u8] = match signer {
            Signer::Hub => b"shoal hub link: hub\n",
            Signer::Member => b"shoal hub link: member\n",
        };
        let mut bytes = role.to_vec();
        for field in self.hello.claim().iter().chain([
            &self.hub_nonce.as_bytes().to_vec(),
            &self.hub_exchange.as_bytes().to_vec(),
        ]) {
            bytes.extend_from_slice(&(field.len() as u32).to_be_bytes());
            bytes.extend_from_slice(field);
        }
        bytes
    }

    /// The salt of the link's keys: the member's nonce, then the hub's.
    pub fn salt(&self) -> Vec<u8> {
        [self.hello.nonce.as_bytes(), self.hub_nonce.as_bytes()].concat()
    }
}
