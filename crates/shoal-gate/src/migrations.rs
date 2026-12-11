use shoal_store::kinds::OnRemove::Cascade;
use shoal_store::schema::{ABSENT_AT_FLOOR, Migration, Schema, TableReference};
use shoal_store::space_records::space_reference;

pub static SCHEMA: Schema = Schema {
    name: "gate",
    package: "crates/shoal-gate",
    version: 2,
    floor: ABSENT_AT_FLOOR,
    migrations: MIGRATIONS,
    rebuilds: &[2],
    generated: include_str!("migrations/schema.sql"),
    kinds: &[],
    table_references: TABLE_REFERENCES,
};

const MIGRATIONS: &[Migration] = &[
    (1, include_str!("migrations/0001_gate.sql"), None),
    (
        2,
        include_str!("migrations/0002_space_references.sql"),
        None,
    ),
];

/// The columns of the gate's tables that name a space's record.
const TABLE_REFERENCES: &[TableReference] = &[
    space_reference("gate_subject_sessions", "space_id", Cascade),
    space_reference("gate_action_verdicts", "space_id", Cascade),
];

#[cfg(test)]
mod tests;
