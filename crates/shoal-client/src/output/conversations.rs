crate::output::one_of! {
    /// The conversation a conversation verb changed: a Shoal thread, or
    /// the issue or PR whose post it changed.
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Conversed {
        Thread(shoal_protocol::threads::Thread),
        Item(crate::forge::items::item::Item),
    }
}
