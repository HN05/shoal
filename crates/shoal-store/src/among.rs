//! Reads of several spaces' records in one query, so that a read of many
//! spaces makes as many queries as a read of one.
use rusqlite::ToSql;
use rusqlite::types::ToSqlOutput;
use shoal_ids::space_ids::SpaceId;

/// The spaces a read covers, which a query binds as the parameter `?1`.
#[derive(Debug, Clone)]
pub struct Among(Vec<SpaceId>);

impl Among {
    pub fn new<'a>(ids: impl IntoIterator<Item = &'a SpaceId>) -> Self {
        Self(ids.into_iter().cloned().collect())
    }

    pub fn ids(&self) -> &[SpaceId] {
        &self.0
    }

    /// SQL true when the space in `column` is among those bound as `?1`.
    pub fn condition(column: &str) -> String {
        format!("{column} IN (SELECT value FROM json_each(?1))")
    }
}

/// The JSON array of the IDs, which [`Among::condition`] reads.
impl ToSql for Among {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let ids = self.0.iter().map(SpaceId::as_str).collect::<Vec<_>>();
        Ok(ToSqlOutput::from(serde_json::Value::from(ids).to_string()))
    }
}

#[cfg(test)]
mod tests;
