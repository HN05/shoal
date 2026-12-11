//! What the daemon's tests of the hub share: two sides of a link, and a
//! stand-in for the hub that a machine joins.
use std::sync::Arc;

use shoal_ids::{
    member_ids::MemberId,
    space_ids::{SpaceId, SpaceNumber},
};
use shoal_protocol::{
    hub::{
        Membership, Route,
        link::{Call, Reply},
    },
    time::UnixTime,
};
use tokio::task::JoinHandle;

use crate::{
    Hub,
    identity::{Identity, KeyPair},
    membership::{self, Joined},
    session::{self, Calls, Side, serve},
    streams::{Answering, Incoming, Outgoing},
};

/// Two sides of a link, each serving it, whose calls each answer with
/// [`Reply::Left`].
pub struct Linked {
    pub opener: Arc<Calls>,
    pub writer: Arc<Calls>,
    _served: [JoinHandle<()>; 2],
}

pub fn linked() -> Linked {
    answering(|_| Reply::Left)
}

/// Two sides of a link, each serving it, whose writer answers each call
/// with `answer` and whose opener answers with [`Reply::Left`].
pub fn answering(answer: impl Fn(Call) -> Reply + Send + Sync + 'static) -> Linked {
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let side = |stream: tokio::io::DuplexStream, side: Side, peer: &str, answer: Answer| {
        let (calls, served) = session::open(stream, side, peer);
        let serving = calls.clone();
        let task = tokio::spawn(async move {
            let answer = |call: Call, _: Answering| std::future::ready((answer(call), ()));
            let pending = std::future::pending();
            serve(served, &serving, &Default::default(), answer, pending).await;
        });
        (calls, task)
    };
    let (opener, first) = side(ours, Side::Member, "the writer", Arc::new(|_| Reply::Left));
    let (writer, second) = side(theirs, Side::Hub, "the opener", Arc::new(answer));
    Linked {
        opener,
        writer,
        _served: [first, second],
    }
}

/// How one side of a link answers each call.
type Answer = Arc<dyn Fn(Call) -> Reply + Send + Sync>;

/// Have `hub` join a stand-in for the hub as the machine `member`, over a
/// link on which the stand-in answers each call with `answer`. The link
/// lasts as long as the returned [`Linked`].
pub async fn join_stand_in(
    hub: &Hub,
    member: &str,
    answer: impl Fn(Call) -> Reply + Send + Sync + 'static,
) -> Linked {
    let key = KeyPair::generate().unwrap();
    let joined = Joined {
        membership: Membership {
            member: MemberId::from(member.to_owned()),
            number: Default::default(),
            name: member.to_owned(),
            through: Route::Command(vec!["true".to_owned()]),
            joined_at: UnixTime::from_seconds(0),
        },
        hub_key: Identity::new(&key).unwrap().public,
        key,
        revoked: false,
    };
    (hub.store.write(move |tx| membership::save(tx, &joined)))
        .await
        .unwrap();
    let link = answering(answer);
    serve_welcomed(hub, link.opener.clone()).await;
    link
}

/// Report `hub`'s machine's spaces over `calls`, as a member reports them
/// over its link to the hub, and number them from each answer.
pub async fn keep_reporting(hub: &Hub, daemon: &dyn crate::daemon::Daemon, calls: &Calls) {
    match hub.keep_reporting(daemon, calls).await {}
}

/// Have `hub`, which joined a hub, serve `calls` as the calls of a link
/// the hub welcomed it on, under the name it has.
pub(crate) async fn serve_welcomed(hub: &Hub, calls: Arc<Calls>) {
    let joined = membership::load(&hub.store.state()).unwrap();
    let Membership {
        member,
        number,
        name,
        ..
    } = joined.membership;
    let link = hub.member.next_link();
    let welcomed = member.clone();
    (hub.store)
        .write(move |tx| membership::welcomed(tx, &welcomed, number, &name, link))
        .await
        .unwrap();
    hub.member.serve(calls, link, member);
}

impl Linked {
    /// A new stream the opener reads and the writer writes, as the answer
    /// to a call.
    pub fn stream(&self) -> (Incoming, Outgoing) {
        crate::streams::pair()
    }
}

/// Keep the membership of the machine `member`, named `name`, which joined
/// the hub at `url` whose key is `hub_key`.
pub fn save_membership(
    tx: &shoal_store::Write<'_>,
    member: &str,
    name: &str,
    (url, hub_key): (&str, &str),
) -> anyhow::Result<()> {
    let joined = Joined {
        membership: Membership {
            member: MemberId::from(member.to_owned()),
            number: Default::default(),
            name: name.to_owned(),
            through: Route::Url(url.parse()?),
            joined_at: UnixTime::from_seconds(0),
        },
        key: KeyPair::from(vec![0]),
        hub_key: hub_key.parse()?,
        revoked: false,
    };
    membership::save(tx, &joined)
}

/// Record the machine `id`, named as its ID, which proves `key`, as a
/// member of the hub without a number.
pub fn record_machine(tx: &shoal_store::Write<'_>, id: &str, key: &str) -> anyhow::Result<()> {
    let stored = crate::members::record::StoredMember::new(id, UnixTime::from_seconds(0));
    let member = (&MemberId::from(id.to_owned()), None);
    crate::members::record::insert(tx, member, &key.parse()?, stored);
    Ok(())
}

/// List `member`'s space `id` in the directory, numbered `number`, with
/// the summary `fields` hold but its ID and number.
pub fn record_listed_space(
    tx: &shoal_store::Write<'_>,
    member: &str,
    (id, number): (&str, u32),
    fields: &serde_json::Value,
) -> anyhow::Result<()> {
    let member = MemberId::from(member.to_owned());
    let listed = (&SpaceId::from(id.to_owned()), SpaceNumber::new(number));
    crate::directory::seed_listed(tx, &member, listed, fields)
}

/// The membership of the machine `member`, which the hub `revoked` or not.
#[cfg(test)]
pub(crate) fn joined(member: &str, revoked: bool) -> Joined {
    let hub_key = KeyPair::generate().unwrap();
    Joined {
        membership: Membership {
            member: MemberId::from(member.to_owned()),
            number: Default::default(),
            name: member.to_owned(),
            through: Route::Command(vec!["true".into()]),
            joined_at: UnixTime::from_seconds(0),
        },
        key: KeyPair::from(vec![0]),
        hub_key: Identity::new(&hub_key).unwrap().public,
        revoked,
    }
}

/// How many calls this machine's outbox keeps for the hub.
pub fn outbox_len(state: &shoal_store::State) -> usize {
    state.all::<crate::telling::OutboxKind>().count()
}

/// A write on `db`, a connection of the hub's tests, over the records of
/// the hub's kinds as well as core's.
#[cfg(test)]
pub(crate) fn write(db: &mut rusqlite::Connection) -> anyhow::Result<shoal_store::Write<'_>> {
    shoal_store::test_support::write_with(db, crate::migrations::TESTED)
}

/// A database of the hub's tests whose members are the machines `ids`,
/// each with a key of its own.
#[cfg(test)]
pub(crate) fn with_machines(ids: &[&str]) -> rusqlite::Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    for (index, id) in ids.iter().enumerate() {
        let key = shoal_protocol::hub::PublicKey::try_from([index as u8 + 1; 32].as_slice());
        record_machine(&tx, id, &key.unwrap().to_string()).unwrap();
    }
    tx.commit().unwrap();
    db
}

/// Each call the hub holds for an offline machine, oldest first, with the
/// machine it holds it for.
pub fn held_calls(state: &shoal_store::State) -> Vec<(MemberId, Call)> {
    crate::queue::held_calls(state)
}
