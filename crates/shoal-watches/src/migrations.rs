use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema};

use crate::carry::KeptKind;
use crate::records::{ChangeKind, DeliveryKind, MemberKind, WatchKind};

pub static SCHEMA: Schema = Schema {
    name: "watches",
    package: "crates/shoal-watches",
    version: 1,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        WatchKind::INFO,
        MemberKind::INFO,
        ChangeKind::INFO,
        DeliveryKind::INFO,
        KeptKind::INFO,
    ],
};

const MIGRATIONS: &[Migration] = &[(1, include_str!("migrations/0001_watches.sql"), None)];

#[cfg(test)]
mod tests;
