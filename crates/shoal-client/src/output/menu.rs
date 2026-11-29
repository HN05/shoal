//! What the bare `shoal` picker prints itself, beside the commands it runs.
crate::output::one_of! {
    /// Shoal's status, for the row of failing cleanup, a thread it opens,
    /// or an approval request it decides.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Picked {
        Status(crate::output::daemon::Status),
        Thread(shoal_protocol::threads::Thread),
        Approval(shoal_protocol::approvals::ApprovalRequest),
    }
}
