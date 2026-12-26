use rusqlite::Connection;

use crate::Store;

#[derive(Clone, Copy, Debug)]
pub enum Changes {
    All,
    Puts,
    Removals,
    /// Puts that replace a record the log already holds.
    Replacements,
    OfKey(&'static str),
}

/// The store refuses them with `error`, as a full disk refuses its writes,
/// from [`Refusal::impose`] until [`lift`]. One refusal at a time holds.
#[derive(Clone, Copy, Debug)]
pub struct Refusal {
    pub kinds: &'static [&'static str],
    pub changes: Changes,
    pub error: &'static str,
}

impl Refusal {
    pub fn of(kinds: &'static [&'static str], error: &'static str) -> Self {
        Self {
            kinds,
            changes: Changes::All,
            error,
        }
    }

    pub fn only(self, changes: Changes) -> Self {
        Self { changes, ..self }
    }

    pub fn impose(&self, db: &Connection) -> rusqlite::Result<()> {
        let kinds = (self.kinds.iter().map(|kind| quoted(kind)))
            .collect::<Vec<_>>()
            .join(",");
        let changes = match self.changes {
            Changes::All => String::new(),
            Changes::Puts => " AND NEW.body IS NOT NULL".to_owned(),
            Changes::Removals => " AND NEW.body IS NULL".to_owned(),
            Changes::Replacements => " AND NEW.body IS NOT NULL AND EXISTS (SELECT 1 FROM log \
                WHERE class='state' AND kind=NEW.kind AND key=NEW.key)"
                .to_owned(),
            Changes::OfKey(key) => format!(" AND NEW.key={}", quoted(key)),
        };
        db.execute_batch(&format!(
            "CREATE TRIGGER refusal BEFORE INSERT ON log
                WHEN NEW.class='state' AND NEW.kind IN ({kinds}){changes}
                BEGIN SELECT RAISE(ABORT, {}); END;",
            quoted(self.error)
        ))
    }

    pub async fn impose_in(self, store: &Store) -> anyhow::Result<()> {
        store.write(move |db| Ok(self.impose(db)?)).await
    }
}

/// The kinds of the state records the store in `db` changed after
/// `after`, each once, which a test refuses in turn.
pub fn kinds_changed_after(
    db: &Connection,
    after: crate::log::Sequence,
) -> anyhow::Result<Vec<String>> {
    let changes = crate::log::Query {
        class: Some(crate::log::EntryClass::State),
        ..crate::log::Query::after(after, u32::MAX)
    };
    let mut kinds: Vec<_> = (crate::log::entries(db, &changes)?.into_iter())
        .filter_map(|entry| entry.header.kind)
        .collect();
    kinds.sort();
    kinds.dedup();
    Ok(kinds)
}

pub fn lift(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("DROP TRIGGER refusal")
}

pub async fn lift_in(store: &Store) -> anyhow::Result<()> {
    store.write(|db| Ok(lift(db)?)).await
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests;
