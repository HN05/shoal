use shoal_protocol::threads::{Listing, Thread};

crate::output::one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum ThreadListing {
        Listing(Listing),
        Thread(Thread),
    }
}
