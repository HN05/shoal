//! The coordination schema: the record kinds and tables of
//! `shoal-coordination` that only it, `shoal-spaces` and the daemon use,
//! with the migrations that bring an older database to this build's
//! version. They live apart from the rest of the subsystem so that two
//! changes that each add a migration conflict here.
use shoal_store::schema::{Migration, RecordEdit, Schema, Step};

use crate::approvals::row::RequestKind;
use crate::code::CodeKind;
use crate::edits::baselines::{BaseKind, CommandKind, EditReportKind};
use crate::edits::records::{EntryKind, NumberingKind, PointerKind, StateKind, SwitchKind};
use crate::scope::tokens::ScopeKind;
use crate::threads::settling::SettlingKind;
use crate::threads::{
    HolderKind, LinkKind, PartyNumberKind, PostFileKind, PostKind, ThreadHoldKind, ThreadStateKind,
};

mod party_numbers;
mod post_numbers;
mod review_holds;

/// The coordination schema.
pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 18,
    floor: 15,
    migrations: MIGRATIONS,
    rebuilds: &[],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[
        ScopeKind::INFO,
        NumberingKind::INFO,
        BaseKind::INFO,
        CommandKind::INFO,
        EditReportKind::INFO,
        EntryKind::INFO,
        StateKind::INFO,
        PointerKind::INFO,
        ThreadStateKind::INFO,
        PostKind::INFO,
        HolderKind::INFO,
        LinkKind::INFO,
        SwitchKind::INFO,
        PostFileKind::INFO,
        CodeKind::INFO,
        RequestKind::INFO,
        SettlingKind::INFO,
        PartyNumberKind::INFO,
        ThreadHoldKind::INFO,
    ],
};

/// The schemas beside core that the stores of the subsystem's tests keep.
#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

// Append schema changes in version order, each in
// `migrations/<version>_<name>.sql`.
const MIGRATIONS: &[Migration] = &[
    (
        16,
        include_str!("migrations/0016_party_numbers.sql"),
        Some(Step::Records(&[RecordEdit::Derive {
            kind: "thread_numbers",
            derive: party_numbers::derive,
        }])),
    ),
    (
        17,
        include_str!("migrations/0017_post_numbers.sql"),
        Some(Step::Records(&[RecordEdit::Derive {
            kind: "thread_posts",
            derive: post_numbers::derive,
        }])),
    ),
    (
        18,
        include_str!("migrations/0018_review_holds.sql"),
        Some(Step::Records(&[RecordEdit::Derive {
            kind: "thread_holds",
            derive: review_holds::derive,
        }])),
    ),
];

#[cfg(test)]
mod tests;
