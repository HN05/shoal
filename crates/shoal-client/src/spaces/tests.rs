use proptest::prelude::*;
use shoal_core::test_support::properties::config;
use shoal_protocol::{model::Space, test_support::generators::space};

proptest! {
    #![proptest_config(config())]

    /// A space the daemon sends reads back as it was, with a worktree
    /// exactly where it had one and a repository wherever it has a worktree.
    #[test]
    fn a_listed_space_reads_back_as_it_was(sent in space()) {
        let json = serde_json::to_value(&sent).unwrap();
        let read: Space = serde_json::from_value(json).unwrap();
        prop_assert_eq!(read.worktree().is_some(), sent.worktree().is_some());
        prop_assert!(read.worktree().is_none() || read.repository_id().is_some());
        prop_assert_eq!(read.clone().into_workspace().is_ok(), sent.worktree().is_some());
        prop_assert_eq!(read, sent);
    }
}
