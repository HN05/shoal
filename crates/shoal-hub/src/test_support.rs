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

pub struct Linked {
    pub opener: Arc<Calls>,
    pub writer: Arc<Calls>,
    _served: [JoinHandle<()>; 2],
}

pub fn linked() -> Linked {
    answering(|_| Reply::Left)
}

pub fn answering(answer: impl Fn(Call) -> Reply + Send + Sync + 'static) -> Linked {
    answering_async(move |call| std::future::ready(answer(call)))
}

pub(crate) fn answering_async<F>(answer: impl Fn(Call) -> F + Send + Sync + 'static) -> Linked
where
    F: Future<Output = Reply> + Send + 'static,
{
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let side = |stream: tokio::io::DuplexStream, side: Side, peer: &str, answer: Answer| {
        let (calls, served) = session::open(stream, side, peer);
        let serving = calls.clone();
        let task = tokio::spawn(async move {
            let answer = |call: Call, _: Answering| {
                let reply = answer(call);
                async move { (reply.await, ()) }
            };
            let pending = std::future::pending();
            serve(served, &serving, &Default::default(), answer, pending).await;
        });
        (calls, task)
    };
    let (opener, first) = side(
        ours,
        Side::Member,
        "the writer",
        Arc::new(|_| Box::pin(std::future::ready(Reply::Left))),
    );
    let (writer, second) = side(
        theirs,
        Side::Hub,
        "the opener",
        Arc::new(move |call| Box::pin(answer(call))),
    );
    Linked {
        opener,
        writer,
        _served: [first, second],
    }
}

type Answer = Arc<dyn Fn(Call) -> futures_util::future::BoxFuture<'static, Reply> + Send + Sync>;

pub async fn join_stand_in(
    hub: &Hub,
    member: &str,
    answer: impl Fn(Call) -> Reply + Send + Sync + 'static,
) -> Linked {
    let link = answering(answer);
    join_over(hub, member, &link).await;
    link
}

pub(crate) async fn join_over(hub: &Hub, member: &str, link: &Linked) {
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
    serve_welcomed(hub, link.opener.clone()).await;
}

pub async fn answer_hub_call(hub: &Hub, daemon: &dyn crate::daemon::Daemon, call: Call) -> Reply {
    hub.answer_hub_call(daemon, call).await.unwrap()
}

pub async fn keep_reporting(hub: &Hub, daemon: &dyn crate::daemon::Daemon, calls: &Calls) {
    match hub.keep_reporting(daemon, calls).await {}
}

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
    hub.serve_link(calls, link, member);
}

impl Linked {
    pub fn stream(&self) -> (Incoming, Outgoing) {
        crate::streams::pair()
    }
}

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

pub fn record_machine(tx: &shoal_store::Write<'_>, id: &str, key: &str) -> anyhow::Result<()> {
    let stored = crate::members::record::StoredMember::new(id, UnixTime::from_seconds(0));
    let member = (&MemberId::from(id.to_owned()), None);
    crate::members::record::insert(tx, member, &key.parse()?, stored);
    Ok(())
}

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

pub fn outbox_len(state: &shoal_store::State) -> usize {
    state.all::<crate::outbox::OutboxKind>().count()
}

#[cfg(test)]
pub(crate) fn write(db: &mut rusqlite::Connection) -> anyhow::Result<shoal_store::Write<'_>> {
    shoal_store::test_support::write_with(db, crate::migrations::TESTED)
}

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

pub fn held_calls(state: &shoal_store::State) -> Vec<(MemberId, Call)> {
    crate::queue::held_calls(state)
}

pub async fn send_outbox(hub: &Hub, daemon: &dyn crate::daemon::Daemon) {
    hub.send_outbox(daemon).await;
}

pub async fn deliver(
    hub: &Hub,
    daemon: &dyn crate::daemon::Daemon,
    call: Call,
) -> anyhow::Result<Reply> {
    hub.answer_hub_call(daemon, call).await
}

pub async fn report_restores(
    hub: &Hub,
    daemon: &dyn crate::daemon::Daemon,
    member: &Hub,
    sender: &MemberId,
) -> anyhow::Result<()> {
    let mut held = crate::directory::Held {
        deferred: crate::notices::reservations::pending(&member.store.state()),
        ..Default::default()
    };
    held.kept.restored = crate::pending_restores::ids(&member.store.state());
    let report = shoal_protocol::hub::directory::Report::Whole(Vec::new());
    let floor = crate::notices::floor(&member.store.state());
    let numbering = hub
        .record_report(
            daemon,
            (sender, report, floor),
            (held, Default::default()),
            None,
        )
        .await?;
    member
        .acknowledge_restores(
            numbering.accepted_restores,
            numbering.notice_floor,
            numbering.reservations,
        )
        .await
}

pub async fn submit_next(
    hub: &Hub,
    member: &Hub,
    sender: &MemberId,
) -> anyhow::Result<Option<Reply>> {
    let Some((_, call)) = crate::outbox::first_outbox(&member.store.state(), false) else {
        return Ok(None);
    };
    let Call::SubmitNotice {
        member,
        number: Some(number),
        notice,
    } = call?
    else {
        anyhow::bail!("expected a notice ready for submission");
    };
    hub.submit_notice(sender, member, number, notice)
        .await
        .map(Some)
}

#[cfg(test)]
pub(crate) fn handed_task(id: &str) -> shoal_protocol::hub::pool::PooledTask {
    let task = shoal_protocol::test_support::pooled_task(id, 4, "laptop", (None, 10));
    shoal_protocol::hub::pool::PooledTask {
        work: shoal_protocol::hub::pool::PooledWork::Handover {
            from: "laptop".to_owned().into(),
            rank: shoal_protocol::rank::CarriedRank {
                priority: None,
                tier: shoal_protocol::rank::Tier::Started,
                created_at: crate::time::UnixTime::from_seconds(1),
            },
        },
        ..task
    }
}
