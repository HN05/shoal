//! The migrations live apart from the rest of the subsystem so that two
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

pub static SCHEMA: Schema = Schema {
    name: "coordination",
    package: "crates/shoal-coordination",
    version: 20,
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

#[cfg(test)]
pub(crate) const TESTED: shoal_store::Schemas = &[&SCHEMA, &shoal_daemon_base::SCHEMA];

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
    (
        19,
        include_str!("migrations/0019_no_hold_requests.sql"),
        Some(Step::Records(&[RecordEdit::Discard {
            kind: "access_requests",
            discards: |request| {
                (request["target"].as_str()).is_some_and(|target| target.starts_with("hold/"))
            },
        }])),
    ),
    (
        20,
        include_str!("migrations/0020_no_user_holds.sql"),
        Some(Step::Records(&[RecordEdit::Discard {
            kind: "access_requests",
            discards: |request| {
                (request["target"].as_str())
                    .is_some_and(|target| target.starts_with("action/user_holds"))
            },
        }])),
    ),
];

#[cfg(test)]
mod tests;
