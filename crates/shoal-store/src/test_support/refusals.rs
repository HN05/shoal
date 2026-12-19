use rusqlite::Connection;

use crate::Store;

/// The changes to its kinds' records that a [`Refusal`] refuses.
#[derive(Clone, Copy, Debug)]
pub enum Changes {
    /// Every put and removal.
    All,
    /// Puts of a new or changed record.
    Puts,
    /// Removals.
    Removals,
    /// Puts that replace a record the log already holds.
    Replacements,
    /// Puts and removals of the record with this key.
    OfKey(&'static str),
}

/// Changes to the records of `kinds` that the store refuses with `error`,
/// as a full disk refuses its writes, from [`Refusal::impose`] until
/// [`lift`]. One refusal at a time holds.
#[derive(Clone, Copy, Debug)]
pub struct Refusal {
    pub kinds: &'static [&'static str],
    pub changes: Changes,
    pub error: &'static str,
}

impl Refusal {
    /// A refusal of every change to the records of `kinds`.
    pub fn of(kinds: &'static [&'static str], error: &'static str) -> Self {
        Self {
            kinds,
            changes: Changes::All,
            error,
        }
    }

    /// This refusal, of only `changes`.
    pub fn only(self, changes: Changes) -> Self {
        Self { changes, ..self }
    }

    /// Refuse the changes in the store in `db`.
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

    /// [`Self::impose`] in `store`.
    pub async fn impose_in(self, store: &Store) -> anyhow::Result<()> {
        store.write(move |db| Ok(self.impose(db)?)).await
    }
}

/// Stop the refusal that [`Refusal::impose`] imposed in the store in `db`.
pub fn lift(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("DROP TRIGGER refusal")
}

/// [`lift`] in `store`.
pub async fn lift_in(store: &Store) -> anyhow::Result<()> {
    store.write(|db| Ok(lift(db)?)).await
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[cfg(test)]
mod tests;
