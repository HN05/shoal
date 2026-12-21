//! The counterpart of [`operations`](crate::operations) for a subsystem
//! whose tables moved into records.
use std::fmt::Display;

use anyhow::{Context, Result, bail};
use schemars::JsonSchema;
use serde::de::{DeserializeOwned, IntoDeserializer, value::Error as ValueError};
use serde::{Deserialize, Serialize};
use shoal_protocol::time::UnixTime;

use crate::kinds::{Index, Key, Kind};
use crate::operations::OperationId;
use crate::state::State;
use crate::transitions::Transition;
use crate::write::Write;

/// Its state stays text until its operation kind decodes it, since each
/// has a closed set of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StoredOperation<S, K, R> {
    pub id: OperationId,
    pub subject: S,
    pub kind: K,
    state: String,
    /// The claim's release clears it. Startup releases the claims of earlier
    /// runs, so a step a crash cut off is unclaimed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim: Option<i64>,
    pub record: R,
    pub created_at: UnixTime,
}

impl<S, K, R> StoredOperation<S, K, R> {
    /// In its first `state` and unclaimed, as a sample a pin or a test names.
    pub fn new(
        id: i64,
        subject: S,
        kind: K,
        state: impl Display,
        record: R,
        created_at: UnixTime,
    ) -> Self {
        Self {
            id: OperationId(id),
            subject,
            kind,
            state: state.to_string(),
            claim: None,
            record,
            created_at,
        }
    }

    pub fn claimed(&self) -> bool {
        self.claim.is_some()
    }

    /// Refuses a state that is none of `St`'s.
    pub fn state<St: DeserializeOwned>(&self) -> Result<St> {
        let text: serde::de::value::StrDeserializer<'_, ValueError> =
            self.state.as_str().into_deserializer();
        St::deserialize(text).with_context(|| {
            format!(
                "operation {} holds the unknown state {}",
                self.id, self.state
            )
        })
    }

    pub fn claim(&self) -> Option<crate::claims::ClaimId> {
        self.claim.map(crate::claims::ClaimId::new)
    }

    pub fn claim_key(&self) -> Option<Key> {
        self.claim.map(|claim| Key::new(claim.to_string()))
    }
}

impl<S: Clone, K: Clone, R: Clone> StoredOperation<S, K, R> {
    /// As the release of its claim leaves it.
    pub fn unclaimed(&self) -> Self {
        Self {
            claim: None,
            ..self.clone()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn claimed_by(&self, claim: i64) -> Self {
        Self {
            claim: Some(claim),
            ..self.clone()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn begun_at(&self, created_at: UnixTime) -> Self {
        Self {
            created_at,
            ..self.clone()
        }
    }
}

/// Its digits pad it so that the kind holds its operations in the order
/// they began.
pub fn key(id: OperationId) -> Key {
    Key::new(format!("{:020}", id.0))
}

pub trait OperationsKind:
    Kind<Record = StoredOperation<Self::Subject, Self::OperationKind, Self::Value>>
{
    type Subject: Clone + Display + PartialEq;
    type OperationKind: Copy + Display + PartialEq;
    /// One enum by kind.
    type Value: Clone;
    const BY_SUBJECT: Index<Self::Record>;
    const BY_KIND: Index<Self::Record>;
}

pub fn start<T: OperationsKind>(
    tx: &Write<'_>,
    writer: &T::Writer,
    subject: &T::Subject,
    kind: T::OperationKind,
    state: impl Display,
    record: T::Value,
) -> OperationId {
    let id = crate::kind_ids::next(tx, writer);
    let operation = StoredOperation::new(id, subject.clone(), kind, state, record, UnixTime::now());
    tx.put(writer, operation);
    OperationId(id)
}

pub fn get<T: OperationsKind>(state: &State, id: OperationId) -> Option<&T::Record> {
    state.get::<T>(&key(id))
}

/// Oldest first.
pub fn of_subject<'s, T: OperationsKind>(
    state: &'s State,
    subject: &T::Subject,
) -> Vec<&'s T::Record> {
    let subject = Key::new(subject.to_string());
    state.find::<T>(&T::BY_SUBJECT, &subject).collect()
}

/// Oldest first.
pub fn of_kind<T: OperationsKind>(state: &State, kind: T::OperationKind) -> Vec<&T::Record> {
    let kind = Key::new(kind.to_string());
    state.find::<T>(&T::BY_KIND, &kind).collect()
}

/// Oldest first.
pub fn all<T: OperationsKind>(state: &State) -> Vec<&T::Record> {
    state.all::<T>().collect()
}

pub fn exists<T: OperationsKind>(
    state: &State,
    subject: &T::Subject,
    kind: T::OperationKind,
) -> bool {
    (of_subject::<T>(state, subject).into_iter()).any(|operation| operation.kind == kind)
}

/// Refused when it does not run.
fn changed<T: OperationsKind>(
    tx: &Write<'_>,
    writer: &T::Writer,
    id: OperationId,
    change: impl FnOnce(&mut T::Record),
) -> Result<()> {
    let state = tx.state();
    let Some(operation) = get::<T>(&state, id) else {
        bail!("{} has no operation {id}", T::NAME);
    };
    let mut operation = operation.clone();
    change(&mut operation);
    tx.put(writer, operation);
    Ok(())
}

pub fn rewrite<T: OperationsKind>(
    tx: &Write<'_>,
    writer: &T::Writer,
    id: OperationId,
    record: T::Value,
) -> Result<()> {
    changed::<T>(tx, writer, id, |operation| operation.record = record)
}

/// Releasing the claim clears it.
pub fn claim<T: OperationsKind>(
    tx: &Write<'_>,
    writer: &T::Writer,
    id: OperationId,
    claim: i64,
) -> Result<()> {
    changed::<T>(tx, writer, id, |operation| operation.claim = Some(claim))
}

pub fn finish<T: OperationsKind>(tx: &Write<'_>, writer: &T::Writer, id: OperationId) {
    tx.remove(writer, &key(id));
}

pub trait OperationLifecycle {
    type Operations: OperationsKind;
    type State: Copy + PartialEq + Display + DeserializeOwned + 'static;
    const KIND: <Self::Operations as OperationsKind>::OperationKind;
    /// Each goes from the first state to the second.
    const MOVES: &'static [(Self::State, Self::State)];
}

/// Refuses a move `L` does not declare; an operation may always stay as it
/// is. An operation of another kind is [`Transition::Gone`] to it.
pub fn transition<L: OperationLifecycle>(
    tx: &Write<'_>,
    writer: &<L::Operations as Kind>::Writer,
    id: OperationId,
    from: &[L::State],
    to: L::State,
) -> Result<Transition<L::State>> {
    if let Some(from) = (from.iter()).find(|from| **from != to && !L::MOVES.contains(&(**from, to)))
    {
        bail!(
            "{} of kind {} never move from {from} to {to}",
            <L::Operations as Kind>::NAME,
            L::KIND
        );
    }
    let state = tx.state();
    let operation = get::<L::Operations>(&state, id).filter(|operation| operation.kind == L::KIND);
    let Some(operation) = operation else {
        return Ok(Transition::Gone);
    };
    let current: L::State = operation.state()?;
    if !from.contains(&current) {
        return Ok(Transition::Stale(current));
    }
    let mut moved = operation.clone();
    moved.state = to.to_string();
    tx.put(writer, moved);
    Ok(Transition::Moved)
}

/// An operation on a space, such as an agent's restart, shows in the
/// space's state.
pub trait Subject {
    fn affects(&self) -> Vec<shoal_protocol::subscriptions::changes::Affected>;
}

impl Subject for shoal_ids::space_ids::SpaceId {
    fn affects(&self) -> Vec<shoal_protocol::subscriptions::changes::Affected> {
        vec![shoal_protocol::subscriptions::changes::Affected::Space(
            self.clone(),
        )]
    }
}

impl Subject for shoal_ids::repository_ids::RepositoryId {
    fn affects(&self) -> Vec<shoal_protocol::subscriptions::changes::Affected> {
        Vec::new()
    }
}

impl Subject for shoal_ids::member_ids::MemberId {
    fn affects(&self) -> Vec<shoal_protocol::subscriptions::changes::Affected> {
        Vec::new()
    }
}

impl Subject for String {
    fn affects(&self) -> Vec<shoal_protocol::subscriptions::changes::Affected> {
        Vec::new()
    }
}

/// Declare a subsystem's operations kind, as
/// `Name(Subject, Kind, Value) kind name;`: a type `Name` that stands for
/// it, what its operations work on, the closed set of their kinds and the
/// record, one enum by kind, that each holds. `subjects` names what a
/// subject is, as `kind(Kind)` for a record of a kind; an operation goes
/// with its subject.
/// Each operation's claim refers to its row of `claims`, whose release
/// clears it.
///
/// `Name::start`, `rewrite`, `claim` and `finish` then write its
/// operations, and this module's functions read them.
#[macro_export]
macro_rules! operations_kind {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($subject:ty, $kind:ty, $value:ty) kind $kind_name:ident;
        subjects = $target:ident($($subjects:tt)*);
        schema = $schema:path;
        writer = $writer:ident;
        $(samples = $samples:expr $(;)?)?
    ) => {
        $crate::stored_record! {
            $(#[$meta])*
            $vis $name($crate::operation_kinds::StoredOperation<$subject, $kind, $value>)
                kind $kind_name
            {
                const REFERENCES: &'static [$crate::kinds::Reference<Self::Record>] = &[
                    $crate::__operation_subjects!($target($($subjects)*)),
                    $crate::kinds::Reference::kind_cleared::<$crate::claims::ClaimsKind>(
                        "claim",
                        $crate::operation_kinds::StoredOperation::claim_key,
                        $crate::operation_kinds::StoredOperation::unclaimed,
                    ),
                ];
                const INDEXES: &'static [$crate::kinds::Index<Self::Record>] = &[
                    <$name as $crate::operation_kinds::OperationsKind>::BY_SUBJECT,
                    <$name as $crate::operation_kinds::OperationsKind>::BY_KIND,
                ];

                fn key(operation: &Self::Record) -> $crate::Key {
                    $crate::operation_kinds::key(operation.id)
                }

                fn affects(
                    _state: &$crate::State,
                    operation: &Self::Record,
                ) -> Vec<$crate::__private::Affected> {
                    $crate::operation_kinds::Subject::affects(&operation.subject)
                }
            }
            schema = $schema;
            writer = $writer;
            $(samples = $samples;)?
        }

        impl $crate::operation_kinds::OperationsKind for $name {
            type Subject = $subject;
            type OperationKind = $kind;
            type Value = $value;
            const BY_SUBJECT: $crate::kinds::Index<Self::Record> = $crate::kinds::Index {
                name: "by_subject",
                key: |operation| Some($crate::Key::new(operation.subject.to_string())),
            };
            const BY_KIND: $crate::kinds::Index<Self::Record> = $crate::kinds::Index {
                name: "by_kind",
                key: |operation| Some($crate::Key::new(operation.kind.to_string())),
            };
        }

        impl $name {
            $vis fn start(
                tx: &$crate::Write<'_>,
                subject: &$subject,
                kind: $kind,
                state: impl std::fmt::Display,
                record: $value,
            ) -> $crate::operations::OperationId {
                $crate::operation_kinds::start::<Self>(
                    tx, &$writer::new(), subject, kind, state, record,
                )
            }

            $vis fn rewrite(
                tx: &$crate::Write<'_>,
                id: $crate::operations::OperationId,
                record: $value,
            ) -> $crate::__private::anyhow::Result<()> {
                $crate::operation_kinds::rewrite::<Self>(tx, &$writer::new(), id, record)
            }

            $vis fn claim(
                tx: &$crate::Write<'_>,
                id: $crate::operations::OperationId,
                claim: i64,
            ) -> $crate::__private::anyhow::Result<()> {
                $crate::operation_kinds::claim::<Self>(tx, &$writer::new(), id, claim)
            }

            $vis fn finish(tx: &$crate::Write<'_>, id: $crate::operations::OperationId) {
                $crate::operation_kinds::finish::<Self>(tx, &$writer::new(), id)
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __operation_subjects {
    (kind($kind:path)) => {
        $crate::kinds::Reference::kind::<$kind>(
            "subject",
            |operation| Some($crate::Key::new(operation.subject.to_string())),
            $crate::kinds::OnRemove::Cascade,
        )
    };
}

/// Declare the states of one kind of operation of an operations kind, as
/// `Name(State) of Operations where kind = Kind::Value { From => To, …; … }`:
/// a type `Name` that stands for it, the closed set `State` it holds, and
/// each move it may make. `Name::transition` is then the only writer that
/// changes the state of an operation of that kind. A kind whose state
/// never changes once it is recorded declares no moves, as `{}`.
#[macro_export]
macro_rules! operation_lifecycle {
    (
        $(#[$meta:meta])*
        $vis:vis $name:ident($state:ty) of $operations:ty where kind = $kind:path {
            $($from:ident => $($to:ident),+);* $(;)?
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {}

        impl $crate::operation_kinds::OperationLifecycle for $name {
            type Operations = $operations;
            type State = $state;
            const KIND: <$operations as $crate::operation_kinds::OperationsKind>::OperationKind =
                $kind;
            const MOVES: &'static [($state, $state)] =
                &[$($((<$state>::$from, <$state>::$to)),+),*];
        }

        impl $name {
            /// Refuses a move the declaration does not allow.
            $vis fn transition(
                tx: &$crate::Write<'_>,
                id: &$crate::operations::OperationId,
                from: &[$state],
                to: $state,
            ) -> $crate::__private::anyhow::Result<$crate::transitions::Transition<$state>> {
                let writer = <<$operations as $crate::kinds::Kind>::Writer>::new();
                $crate::operation_kinds::transition::<Self>(tx, &writer, *id, from, to)
            }
        }
    };
}

#[cfg(test)]
mod tests;
