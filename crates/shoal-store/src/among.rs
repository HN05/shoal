//! Reads of several spaces' records in one query, so that a read of many
//! spaces makes as many queries as a read of one.
use rusqlite::ToSql;
use rusqlite::types::ToSqlOutput;
use shoal_ids::space_ids::SpaceId;

/// The records a read covers, spaces unless `I` names another kind of ID,
/// which a query binds as the parameter `?1`.
#[derive(Debug, Clone)]
pub struct Among<I = SpaceId>(Vec<I>);

impl<I: Clone> Among<I> {
    pub fn new<'a>(ids: impl IntoIterator<Item = &'a I>) -> Self
    where
        I: 'a,
    {
        Self(ids.into_iter().cloned().collect())
    }

    pub fn ids(&self) -> &[I] {
        &self.0
    }
}

impl Among {
    /// SQL true when the ID in `column` is among those bound as `?1`.
    pub fn condition(column: &str) -> String {
        format!("{column} IN (SELECT value FROM json_each(?1))")
    }
}

/// The JSON array of the IDs, which [`Among::condition`] reads.
impl<I: AsRef<str>> ToSql for Among<I> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let ids = self.0.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
        Ok(ToSqlOutput::from(serde_json::Value::from(ids).to_string()))
    }
}

#[cfg(test)]
mod tests;
