//! What the bare `shoal` picker prints itself, beside the commands it runs.
crate::output::one_of! {
    /// Shoal's status, for the row of failing cleanup, or a thread it opens.
    pub enum Picked {
        Status(crate::output::daemon::Status),
        Thread(shoal_protocol::threads::Thread),
    }
}
