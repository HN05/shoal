use super::{
    AgentMethod, AlertMethod, AppMethod, ApprovalMethod, AssignmentMethod, BranchMethod,
    ChatMethod, CiMethod, ConfigMethod, ContainerMethod, ConversionMethod, DaemonMethod,
    DemoMethod, DeviceMethod, DiffMethod, EditMethod, ExecutionMethod, ExitRequest, FileMethod,
    HubMethod, ItemMethod, LaunchMethod, MachineMethod, MergingMethod, OperationMethod,
    OverviewMethod, PermissionMethod, PlaceMethod, PortMethod, QueueMethod, Reattach,
    RecoveryMethod, RemovalMethod, RepositoryMethod, ResourceMethod, ReviewMethod, SecretMethod,
    SimulatorMethod, SpaceMethod, SubscriptionMethod, ThreadMethod, TriggerMethod, VERSION,
    WatchMethod, WorkspaceMethod,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Request {
    pub protocol: u32,
    pub id: u64,
    /// The machine that answers a listing, or the preparation of a worktree
    /// that its space does not work in, whose space names no machine: every
    /// machine has the user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listing_on: Option<crate::hub::Location>,
    pub method: Method,
    #[serde(default)]
    pub scope: Option<crate::scope_tokens::ScopeToken>,
    /// What the gateway presents with a request it makes or relays for a
    /// device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway: Option<crate::devices::GatewayPass>,
}

impl Request {
    /// An unscoped request, which `shoal-client`'s connection gives its
    /// caller's scope.
    pub fn new(method: impl Into<Method>) -> Self {
        Self {
            protocol: VERSION,
            id: 1,
            listing_on: None,
            method: method.into(),
            scope: None,
            gateway: None,
        }
    }
}

/// What every release's request carries, which a daemon reads from a
/// request whose method it cannot decode, to refuse one of another protocol
/// as such.
#[derive(Debug, Deserialize)]
pub struct Envelope {
    pub protocol: u32,
    pub id: u64,
}

/// Every request; each decodes from its own spelling.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Method {
    /// Answered before the protocol check and authorization.
    Reattach(Reattachment),
    /// Answered before the protocol check.
    Exit(ExitRequest),
    /// Long-lived: a hub member's link, checked against the protocol after
    /// it is read, so the hub can tell a member of another release why it
    /// refuses it.
    HubLink(crate::hub::link::Opening),
    Operation(Operation),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reattachment {
    /// Long-lived: an execution connection resumed after a daemon restart.
    Reattach(Reattach),
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Operation {
    Daemon(DaemonMethod),
    Repository(RepositoryMethod),
    Workspace(WorkspaceMethod),
    Space(SpaceMethod),
    Place(PlaceMethod),
    Permission(PermissionMethod),
    Config(ConfigMethod),
    Diff(DiffMethod),
    Merging(MergingMethod),
    Removal(RemovalMethod),
    Recovery(RecoveryMethod),
    Execution(ExecutionMethod),
    Assignment(AssignmentMethod),
    Agent(AgentMethod),
    Chat(ChatMethod),
    Conversion(ConversionMethod),
    Launch(LaunchMethod),
    Queue(QueueMethod),
    Overview(OverviewMethod),
    Demo(DemoMethod),
    File(FileMethod),
    Item(ItemMethod),
    Ci(CiMethod),
    Branch(BranchMethod),
    Alert(AlertMethod),
    Operations(OperationMethod),
    Thread(ThreadMethod),
    Edit(EditMethod),
    Review(ReviewMethod),
    Approval(ApprovalMethod),
    Port(PortMethod),
    Secret(SecretMethod),
    Resource(ResourceMethod),
    Simulator(SimulatorMethod),
    Container(ContainerMethod),
    Subscription(SubscriptionMethod),
    Trigger(TriggerMethod),
    Watch(WatchMethod),
    Hub(HubMethod),
    App(AppMethod),
    Machine(MachineMethod),
    Device(DeviceMethod),
}

impl Method {
    pub fn name(&self) -> String {
        name_of(serde_json::to_value(self))
    }

    /// Daemon administration, which must reach a daemon of any release.
    pub fn controls_daemon(&self) -> bool {
        match self {
            Self::Reattach(_) | Self::HubLink(_) => false,
            Self::Exit(_) => true,
            Self::Operation(operation) => operation.controls_daemon(),
        }
    }

    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::Reattach(_) => Lifetime::Resumed,
            Self::Exit(_) => Lifetime::Reply,
            Self::HubLink(_) => Lifetime::Open,
            Self::Operation(operation) => operation.lifetime(),
        }
    }

    /// Whether sending the request again leaves the same state. Resuming a
    /// connection, an exit and a hub link never do.
    pub fn repeatable(&self) -> bool {
        match self {
            Self::Reattach(_) | Self::Exit(_) | Self::HubLink(_) => false,
            Self::Operation(operation) => operation.repeatable(),
        }
    }

    pub fn holds_connection(&self) -> bool {
        self.lifetime() != Lifetime::Reply
    }

    /// Long-lived requests whose clients send them again when the daemon
    /// closes the connection unanswered, as across a restart.
    pub fn retries_when_closed(&self) -> bool {
        self.lifetime() == Lifetime::Resumed
    }
}

pub fn name_of(spelled: serde_json::Result<serde_json::Value>) -> String {
    match spelled {
        Ok(serde_json::Value::String(name)) => name,
        Ok(serde_json::Value::Object(fields)) => fields
            .into_iter()
            .next()
            .map(|(name, _)| name)
            .unwrap_or_default(),
        _ => String::new(),
    }
}

impl Operation {
    /// Daemon administration, which must reach a daemon of any release.
    pub fn controls_daemon(&self) -> bool {
        match self {
            Self::Daemon(method) => method.controls_daemon(),
            Self::Repository(_)
            | Self::Workspace(_)
            | Self::Space(_)
            | Self::Place(_)
            | Self::Permission(_)
            | Self::Config(_)
            | Self::Diff(_)
            | Self::Merging(_)
            | Self::Removal(_)
            | Self::Recovery(_)
            | Self::Execution(_)
            | Self::Assignment(_)
            | Self::Agent(_)
            | Self::Chat(_)
            | Self::Conversion(_)
            | Self::Launch(_)
            | Self::Queue(_)
            | Self::Overview(_)
            | Self::Demo(_)
            | Self::File(_)
            | Self::Item(_)
            | Self::Ci(_)
            | Self::Branch(_)
            | Self::Alert(_)
            | Self::Operations(_)
            | Self::Thread(_)
            | Self::Edit(_)
            | Self::Review(_)
            | Self::Approval(_)
            | Self::Port(_)
            | Self::Secret(_)
            | Self::Resource(_)
            | Self::Simulator(_)
            | Self::Container(_)
            | Self::Subscription(_)
            | Self::Trigger(_)
            | Self::Watch(_)
            | Self::Hub(_)
            | Self::App(_)
            | Self::Machine(_)
            | Self::Device(_) => false,
        }
    }

    pub fn lifetime(&self) -> Lifetime {
        match self {
            Self::Repository(method) => method.lifetime(),
            Self::Space(method) => method.lifetime(),
            Self::Diff(method) => method.lifetime(),
            Self::Execution(method) => method.lifetime(),
            Self::Agent(method) => method.lifetime(),
            Self::Launch(method) => method.lifetime(),
            Self::Queue(method) => method.lifetime(),
            Self::Item(method) => method.lifetime(),
            Self::Alert(method) => method.lifetime(),
            Self::Operations(method) => method.lifetime(),
            Self::Thread(method) => method.lifetime(),
            Self::Review(method) => method.lifetime(),
            Self::Subscription(method) => method.lifetime(),
            Self::Demo(method) => method.lifetime(),
            Self::App(method) => method.lifetime(),
            Self::Hub(method) => method.lifetime(),
            Self::File(method) => method.lifetime(),
            Self::Recovery(method) => method.lifetime(),
            Self::Overview(method) => method.lifetime(),
            Self::Daemon(_)
            | Self::Workspace(_)
            | Self::Place(_)
            | Self::Permission(_)
            | Self::Config(_)
            | Self::Merging(_)
            | Self::Chat(_)
            | Self::Conversion(_)
            | Self::Removal(_)
            | Self::Assignment(_)
            | Self::Ci(_)
            | Self::Branch(_)
            | Self::Edit(_)
            | Self::Approval(_)
            | Self::Port(_)
            | Self::Secret(_)
            | Self::Resource(_)
            | Self::Simulator(_)
            | Self::Container(_)
            | Self::Trigger(_)
            | Self::Watch(_)
            | Self::Machine(_)
            | Self::Device(_) => Lifetime::Reply,
        }
    }
}

impl From<ExitRequest> for Method {
    fn from(exit: ExitRequest) -> Self {
        Self::Exit(exit)
    }
}

impl From<Operation> for Method {
    fn from(operation: Operation) -> Self {
        Self::Operation(operation)
    }
}

macro_rules! from_domains {
    ($($variant:ident($method:ty)),+ $(,)?) => {$(
        impl From<$method> for Operation {
            fn from(method: $method) -> Self {
                Self::$variant(method)
            }
        }

        impl From<$method> for Method {
            fn from(method: $method) -> Self {
                Self::Operation(method.into())
            }
        }
    )+};
}

from_domains!(
    Daemon(DaemonMethod),
    Repository(RepositoryMethod),
    Workspace(WorkspaceMethod),
    Space(SpaceMethod),
    Place(PlaceMethod),
    Permission(PermissionMethod),
    Config(ConfigMethod),
    Diff(DiffMethod),
    Merging(MergingMethod),
    Removal(RemovalMethod),
    Recovery(RecoveryMethod),
    Execution(ExecutionMethod),
    Assignment(AssignmentMethod),
    Agent(AgentMethod),
    Chat(ChatMethod),
    Conversion(ConversionMethod),
    Launch(LaunchMethod),
    Queue(QueueMethod),
    Overview(OverviewMethod),
    Demo(DemoMethod),
    File(FileMethod),
    Item(ItemMethod),
    Ci(CiMethod),
    Branch(BranchMethod),
    Alert(AlertMethod),
    Operations(OperationMethod),
    Thread(ThreadMethod),
    Edit(EditMethod),
    Review(ReviewMethod),
    Approval(ApprovalMethod),
    Port(PortMethod),
    Secret(SecretMethod),
    Resource(ResourceMethod),
    Simulator(SimulatorMethod),
    Container(ContainerMethod),
    Subscription(SubscriptionMethod),
    Trigger(TriggerMethod),
    Watch(WatchMethod),
    Hub(HubMethod),
    App(AppMethod),
    Machine(MachineMethod),
    Device(DeviceMethod),
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifetime {
    /// Until the reply.
    Reply,
    /// Until either side hangs up, as an execution or a stream does.
    Open,
    /// Until either side hangs up; the client sends it again when the daemon
    /// closes the connection unanswered, as across a restart.
    Resumed,
}
