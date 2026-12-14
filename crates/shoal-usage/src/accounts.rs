use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::usage::Account;
use shoal_store::{
    Key, State, Write,
    kinds::{OnRemove, Reference},
};

shoal_store::stored_record! {
    pub(crate) AccountKind(ExecutionAccount) kind usage_accounts {
        const REFERENCES: &'static [Reference<ExecutionAccount>] = &[Reference::kind::<shoal_store::space_records::SpaceKind>(
            "space",
            space_key,
            OnRemove::Cascade,
        )];

        fn key(record: &ExecutionAccount) -> Key {
            Key::new(record.execution.as_str())
        }

        fn space(record: &ExecutionAccount) -> Option<SpaceId> {
            Some(record.space.clone())
        }
    }
    schema = crate::migrations::SCHEMA;
    writer = AccountWriter;
    samples = tests::samples();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ExecutionAccount {
    space: SpaceId,
    execution: ExecutionId,
    account: Account,
}

fn space_key(record: &ExecutionAccount) -> Option<Key> {
    Some(Key::new(record.space.as_str()))
}

pub fn record_account(
    tx: &Write<'_>,
    space: &SpaceId,
    execution: &ExecutionId,
    account: Option<Account>,
) {
    let Some(account) = account else {
        tx.remove(&AccountWriter::new(), &Key::new(execution.as_str()));
        return;
    };
    let record = ExecutionAccount {
        space: space.clone(),
        execution: execution.clone(),
        account,
    };
    tx.put(&AccountWriter::new(), record);
}

pub(crate) fn of(state: &State, execution: &ExecutionId) -> Option<Account> {
    let record = state.get::<AccountKind>(&Key::new(execution.as_str()))?;
    Some(record.account.clone())
}

#[cfg(test)]
mod tests;
