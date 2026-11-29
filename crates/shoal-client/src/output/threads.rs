//! What `shoal thread` prints.
use shoal_protocol::threads::{Listing, Thread};

crate::output::one_of! {
    /// What `shoal thread list` prints: the threads it lists, or the thread
    /// its picker read or replied in.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum ThreadListing {
        Listing(Listing),
        Thread(Thread),
    }
}
