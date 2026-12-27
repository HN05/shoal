use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail};
use futures_util::{FutureExt as _, future::LocalBoxFuture};
use serde::{Deserialize, Serialize};
use shoal_core::test_support::replay::{AwaitedAction, AwaitedReplay, Picks};
use shoal_daemon_base::alerts::kept_unread;
use shoal_ids::watch_ids::WatchId;
use shoal_store::State;

use crate::carry;
use crate::evaluate::Look;
use crate::records::{self, Position, SentAlert, StoredChange, StoredDelivery, StoredWatch, What};
use crate::stand_in::{Fixture, path};

mod tests;

/// The entity the watch follows.
const ENTITY: &str = "three";
const LONG_AGO: i64 = 1;

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Spec {
    watch: Saved,
    member: Followed,
    waiting: BTreeMap<i64, Change>,
    number: i64,
    told: Told,
    catching_up: bool,
    heard: BTreeSet<i64>,
    repeated: bool,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Saved {
    NoWatch,
    Watching(Watch),
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Watch {
    id: i64,
    begun: bool,
    suspended: i64,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Followed {
    NoMember,
    Follows(Member),
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Member {
    cursor: i64,
    behind: bool,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Change {
    Happened(i64),
    Gap,
    Added,
    AccessLost,
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(tag = "tag", content = "value")]
enum Told {
    Nothing,
    Unread(Alert),
    Heard(Alert),
}

#[derive(Serialize, Deserialize, PartialEq)]
struct Alert {
    changes: BTreeSet<i64>,
    shown: BTreeSet<i64>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(tag = "tag", content = "value")]
enum Access {
    Refused,
    Unknown,
}

/// What the store has of the space's watch, in its records or beside its
/// removal record.
#[derive(Default)]
struct Stored {
    watch: Option<StoredWatch>,
    members: Vec<records::Member>,
    changes: Vec<StoredChange>,
    delivery: Option<StoredDelivery>,
}

struct Code {
    fixture: Fixture,
    /// Whether the space is removed, or its restore has yet to end.
    away: bool,
    look: Option<Look>,
    happened: i64,
    /// Every watch the space saved, the oldest first.
    saved: Vec<WatchId>,
    /// The events the last alert named.
    shown: BTreeSet<i64>,
    heard: BTreeSet<i64>,
    repeated: bool,
}

impl Code {
    fn observe(&self) -> Result<Spec> {
        let state = self.fixture.watches.store.state();
        let stored = self.stored(&state);
        let delivery =
            (stored.delivery).unwrap_or_else(|| StoredDelivery::new(self.fixture.owner.clone()));
        Ok(Spec {
            watch: self.watch(stored.watch.as_ref())?,
            member: match stored.members.first() {
                None => Followed::NoMember,
                Some(member) => Followed::Follows(Member {
                    cursor: match member.position {
                        Some(Position::Event { last, .. }) => last,
                        _ => bail!("the member has no cursor"),
                    },
                    behind: member.behind,
                }),
            },
            waiting: (stored.changes.iter())
                .map(|waits| Ok((waits.number, change(&waits.heard.what)?)))
                .collect::<Result<_>>()?,
            number: delivery.next,
            told: match delivery.alert {
                None => Told::Nothing,
                Some(sent) if kept_unread(&state, sent.alert) => Told::Unread(self.alert(sent)),
                Some(sent) => Told::Heard(self.alert(sent)),
            },
            catching_up: delivery.catching_up,
            heard: self.heard.clone(),
            repeated: self.repeated,
        })
    }

    fn stored(&self, state: &State) -> Stored {
        let owner = &self.fixture.owner;
        if self.away {
            assert!(records::watches_of(state, owner).is_empty());
            let kept = carry::kept_of(state, owner).cloned();
            return kept.map_or_else(Stored::default, |mut kept| {
                let watched = kept.watches.pop();
                Stored {
                    members: (watched.iter())
                        .flat_map(|watched| watched.members.clone())
                        .collect(),
                    watch: watched.map(|watched| watched.watch),
                    changes: kept.changes,
                    delivery: Some(kept.delivery),
                }
            });
        }
        assert!(carry::kept_of(state, owner).is_none());
        let watch = records::watches_of(state, owner).into_iter().next();
        Stored {
            members: watch.map_or_else(Vec::new, |watch| records::members_of(state, &watch.id)),
            watch: watch.cloned(),
            changes: (records::changes_of(state, owner).into_iter())
                .cloned()
                .collect(),
            delivery: Some(records::delivery(state, owner)),
        }
    }

    fn watch(&self, stored: Option<&StoredWatch>) -> Result<Saved> {
        let Some(stored) = stored else {
            return Ok(Saved::NoWatch);
        };
        let place = self.saved.iter().position(|id| *id == stored.id);
        Ok(Saved::Watching(Watch {
            id: i64::try_from(place.context("an unknown watch")?)? + 1,
            begun: stored.begun,
            suspended: (stored.suspended).map_or(0, |suspension| suspension.completions.into()),
        }))
    }

    fn alert(&self, sent: SentAlert) -> Alert {
        Alert {
            changes: sent.changes.into_iter().collect(),
            shown: self.shown.clone(),
        }
    }
}

fn change(what: &What) -> Result<Change> {
    Ok(match what {
        What::Event { text } => Change::Happened(event(text).context("another event")?),
        What::Gap { .. } => Change::Gap,
        What::Added { .. } => Change::Added,
        What::AccessLost => Change::AccessLost,
        What::Removed | What::Fact(_) => bail!("the model has no {what:?}"),
    })
}

fn event(text: &str) -> Option<i64> {
    text.rsplit_once("event ")?.1.parse().ok()
}

fn events(message: &str) -> BTreeSet<i64> {
    message.lines().filter_map(event).collect()
}

fn start() -> LocalBoxFuture<'static, Result<Code>> {
    async {
        let fixture = Fixture::new().await;
        fixture.world.add(ENTITY, "s3", &[]);
        fixture.world.reach("s", &[ENTITY]);
        Ok(Code {
            fixture,
            away: false,
            look: None,
            happened: 0,
            saved: Vec::new(),
            shown: BTreeSet::new(),
            heard: BTreeSet::new(),
            repeated: false,
        })
    }
    .boxed_local()
}

type Taken<'a> = LocalBoxFuture<'a, Result<()>>;

fn taken<'a>() -> Taken<'a> {
    async { Ok(()) }.boxed_local()
}

fn happen<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.happened += 1;
    let text = format!("event {}", code.happened);
    code.fixture.world.event(ENTITY, &text);
    taken()
}

fn expire<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.fixture.world.expire(ENTITY);
    taken()
}

fn hide<'a>(code: &'a mut Code, picks: &'a Picks) -> Taken<'a> {
    async {
        let world = &code.fixture.world;
        match picks.get("now")? {
            Access::Refused => world.refuse(ENTITY),
            Access::Unknown => world.lose_track(ENTITY),
        }
        Ok(())
    }
    .boxed_local()
}

fn show<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.fixture.world.allow(ENTITY);
    code.fixture.world.find(ENTITY);
    taken()
}

fn deafen<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.fixture.deafen(true);
    taken()
}

fn hear<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.fixture.deafen(false);
    taken()
}

fn save<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.save("s").await;
        let state = code.fixture.watches.store.state();
        let saved = records::watches_of(&state, &code.fixture.owner);
        code.saved
            .extend(saved.first().map(|watch| watch.id.clone()));
        Ok(())
    }
    .boxed_local()
}

fn unwatch<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        let fixture = &code.fixture;
        (fixture.watches)
            .end(&*fixture.world, &fixture.owner, &[path("s")])
            .await?;
        Ok(())
    }
    .boxed_local()
}

fn begin<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        let fixture = &code.fixture;
        let read = fixture.watches.read(&*fixture.world, &fixture.owner).await;
        code.look = Some(read.context("nothing to look at")?.0);
        Ok(())
    }
    .boxed_local()
}

fn begin_unanswered<'a>(code: &'a mut Code, picks: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.world.fail("s");
        begin(code, picks).await?;
        code.fixture.world.answer("s");
        Ok(())
    }
    .boxed_local()
}

fn record<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        let look = code.look.take().context("no look began")?;
        if code.fixture.watches.record(look).await? {
            let unread = code.fixture.unread();
            code.shown = events(unread.last().context("no alert")?);
        }
        Ok(())
    }
    .boxed_local()
}

fn read<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        for message in code.fixture.read().await {
            let read = events(&message);
            code.repeated |= !code.heard.is_disjoint(&read);
            code.heard.extend(read);
        }
        Ok(())
    }
    .boxed_local()
}

fn complete<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.done(LONG_AGO).await;
        Ok(())
    }
    .boxed_local()
}

fn undo<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    code.fixture.undo();
    taken()
}

/// Removing it again before its restore ends takes the same steps.
fn remove<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.remove(LONG_AGO).await;
        code.away = true;
        Ok(())
    }
    .boxed_local()
}

fn reopen<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.reopen().await;
        Ok(())
    }
    .boxed_local()
}

fn give_back<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.fixture.give_back().await;
        code.away = false;
        Ok(())
    }
    .boxed_local()
}

fn restart<'a>(code: &'a mut Code, _: &'a Picks) -> Taken<'a> {
    async {
        code.look = None;
        code.fixture.restart().await;
        let watches = &code.fixture.watches;
        watches.finish_restores().await?;
        code.away &= !shoal_store::spaces::exists(&watches.store.state(), &code.fixture.owner);
        Ok(())
    }
    .boxed_local()
}

fn replay() -> AwaitedReplay<Code, Spec> {
    let actions: [(&str, AwaitedAction<Code>); 20] = [
        ("init", |_, _| taken()),
        ("happen", happen),
        ("expire", expire),
        ("hide", hide),
        ("show", show),
        ("deafen", deafen),
        ("hear", hear),
        ("save", save),
        ("unwatch", unwatch),
        ("begin", begin),
        ("beginUnanswered", begin_unanswered),
        ("record", record),
        ("read", read),
        ("complete", complete),
        ("undo", undo),
        ("remove", remove),
        ("removeAgain", remove),
        ("reopen", reopen),
        ("giveBack", give_back),
        ("restart", restart),
    ];
    AwaitedReplay::new(
        start,
        |code| async { code.observe() }.boxed_local(),
        actions,
    )
}
