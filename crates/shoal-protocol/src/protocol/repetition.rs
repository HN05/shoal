//! Requests that leave the same state when sent again: reads, follows and
//! waits, and changes that are idempotent by design, such as a sync. A
//! command whose answered requests were all repeatable continues from its
//! own arguments after an update replaced Shoal while it ran.
use super::Operation;

impl Operation {
    pub fn repeatable(&self) -> bool {
        match self {
            Self::Daemon(method) => method.repeatable(),
            Self::Repository(method) => method.repeatable(),
            Self::Workspace(method) => method.repeatable(),
            Self::Space(method) => method.repeatable(),
            Self::Place(method) => method.repeatable(),
            Self::Permission(method) => method.repeatable(),
            Self::Config(method) => method.repeatable(),
            Self::Diff(method) => method.repeatable(),
            Self::Merging(method) => method.repeatable(),
            Self::Removal(method) => method.repeatable(),
            Self::Recovery(method) => method.repeatable(),
            Self::Execution(method) => method.repeatable(),
            Self::Assignment(method) => method.repeatable(),
            Self::Agent(method) => method.repeatable(),
            Self::Chat(method) => method.repeatable(),
            Self::Conversion(method) => method.repeatable(),
            Self::Launch(method) => method.repeatable(),
            Self::Queue(method) => method.repeatable(),
            Self::Overview(method) => method.repeatable(),
            Self::Demo(method) => method.repeatable(),
            Self::File(method) => method.repeatable(),
            Self::Item(method) => method.repeatable(),
            Self::Ci(method) => method.repeatable(),
            Self::Branch(method) => method.repeatable(),
            Self::Alert(method) => method.repeatable(),
            Self::Operations(method) => method.repeatable(),
            Self::Thread(method) => method.repeatable(),
            Self::Edit(method) => method.repeatable(),
            Self::Review(method) => method.repeatable(),
            Self::Approval(method) => method.repeatable(),
            Self::Port(method) => method.repeatable(),
            Self::Secret(method) => method.repeatable(),
            Self::Resource(method) => method.repeatable(),
            Self::Simulator(method) => method.repeatable(),
            Self::Container(method) => method.repeatable(),
            Self::Subscription(method) => method.repeatable(),
            Self::Trigger(method) => method.repeatable(),
            Self::Watch(method) => method.repeatable(),
            Self::Hub(method) => method.repeatable(),
            Self::App(method) => method.repeatable(),
            Self::Machine(method) => method.repeatable(),
            Self::Device(method) => method.repeatable(),
        }
    }
}

#[cfg(test)]
mod tests;
