//! The link messages the tests build, which
//! `scripts/train_link_dictionary.py` trains the dictionary from. While
//! `HUB_LINK_SAMPLES` names a directory, each message a debug build's link
//! compresses goes there as MessagePack, and as JSON to compare the two
//! encodings by. Debug builds alone record them, so that the daemons the
//! tests start do too.
use std::{
    path::PathBuf,
    sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    },
};

use serde::Serialize;

static DIRECTORY: LazyLock<Option<PathBuf>> =
    LazyLock::new(|| std::env::var_os("HUB_LINK_SAMPLES").map(PathBuf::from));

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Keep `message`, whose MessagePack is `encoded`, while the tests record
/// samples.
pub fn keep(message: &impl Serialize, encoded: &[u8]) {
    let Some(directory) = DIRECTORY.as_ref() else {
        return;
    };
    let name = format!(
        "{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let json = serde_json::to_vec(message).expect("a link message writes as JSON");
    for (extension, bytes) in [("msgpack", encoded), ("json", &json)] {
        let path = directory.join(format!("{name}.{extension}"));
        std::fs::write(&path, bytes)
            .unwrap_or_else(|error| panic!("write {}: {error}", path.display()));
    }
}
