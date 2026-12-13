use super::*;
use proptest::prelude::*;
use std::time::{Duration, UNIX_EPOCH};

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]
    #[test]
    fn only_missing_or_changed_files_count(files in prop::collection::vec((0..100_000u64, 0..4u8), 0..100)) {
        let mut seed = Listing::default();
        let mut workspace = Listing::default();
        let mut expected = 0;
        for (index, (allocated, change)) in files.into_iter().enumerate() {
            let path = PathBuf::from(index.to_string());
            let mut file = File { size: 10, modified: UNIX_EPOCH, allocated };
            workspace.0.insert(path.clone(), file.clone());
            if change != 0 { expected += allocated; }
            match change {
                0 => file.allocated = 0,
                1 => file.size += 1,
                2 => file.modified += Duration::from_nanos(1),
                _ => continue,
            }
            seed.0.insert(path, file);
        }
        prop_assert_eq!(workspace.bytes_beyond(&seed), expected);
    }
}
