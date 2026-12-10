crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Picked {
        Status(crate::output::daemon::Status),
        Thread(shoal_protocol::threads::Thread),
        Approval(shoal_protocol::approvals::ApprovalRequest),
    }
}
