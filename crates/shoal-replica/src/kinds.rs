use shoal_protocol::subscriptions::records::RecordKind;

/// Whether a kind's records hold a machine's current state. One stream
/// numbers a machine's changes to every state kind, so a catch-up resumes
/// them from one cursor or takes a snapshot of them all.
pub fn is_state(kind: RecordKind) -> bool {
    match kind {
        RecordKind::Repository
        | RecordKind::Space
        | RecordKind::Link
        | RecordKind::Sessions
        | RecordKind::Thread
        | RecordKind::Approval
        | RecordKind::Alert => true,
        RecordKind::LogEntry | RecordKind::OpenItems | RecordKind::OpenItem => false,
    }
}
