//! Caffeines: each `keep_awake` level, with a time and without one.
use anyhow::Result;
use serde_json::json;
use shoal_protocol::caffeine::Caffeine;

use crate::cli::leaf::tests::decoded;

pub(in crate::cli::leaf::tests) fn caffeines() -> Result<Vec<Caffeine>> {
    decoded(vec![
        json!({"since": 1795900000, "level": "on"}),
        json!({"since": 1795900100, "level": "off", "until": 1795907300}),
        json!({"since": 1795900200, "level": "finish", "until": 1795903800}),
        json!({"since": 1795900300, "level": "handover"}),
    ])
}
