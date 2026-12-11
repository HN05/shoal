use std::sync::Mutex;

use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Holder {
    Pool,
    Local,
}

/// When a machine's claim moves the launch from the pool to it, relative to
/// the answer of the first holder the lookup asks.
#[derive(Clone, Copy)]
enum Claimed {
    BeforeTheAnswer,
    AfterTheAnswer,
}

/// A launch from the firing `nightly` in the space `work`, which a claim
/// moves from the pool to this machine while the lookup runs.
struct Moving {
    held_by: Mutex<Holder>,
    claimed: Claimed,
}

impl Moving {
    fn new(claimed: Claimed) -> Self {
        Self {
            held_by: Mutex::new(Holder::Pool),
            claimed,
        }
    }

    fn answer(&self, asked: Holder) -> Option<SpaceId> {
        let mut held_by = self.held_by.lock().unwrap();
        let claim = |held_by: &mut Holder| *held_by = Holder::Local;
        if let Claimed::BeforeTheAnswer = self.claimed {
            claim(&mut held_by);
        }
        let answer = (*held_by == asked).then(|| SpaceId::from("work"));
        claim(&mut held_by);
        answer
    }
}

impl LaunchHolders for Moving {
    fn pooled<'a>(&'a self, _: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async move { Ok(self.answer(Holder::Pool)) })
    }

    fn local<'a>(&'a self, _: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async move { Ok(self.answer(Holder::Local)) })
    }
}

async fn found(claimed: Claimed) -> Option<SpaceId> {
    let firing = FiringId::from("nightly");
    launch_of(&Moving::new(claimed), &firing).await.unwrap()
}

#[tokio::test]
async fn a_launch_claimed_before_the_pool_answers_is_found_on_this_machine() {
    assert_eq!(found(Claimed::BeforeTheAnswer).await, Some("work".into()));
}

#[tokio::test]
async fn a_launch_claimed_after_the_first_answer_is_found_in_the_pool() {
    assert_eq!(found(Claimed::AfterTheAnswer).await, Some("work".into()));
}

/// A pool that cannot answer, beside this machine's launch in `local`.
struct Unreachable {
    local: Option<SpaceId>,
}

impl LaunchHolders for Unreachable {
    fn pooled<'a>(&'a self, _: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async { Err(anyhow::anyhow!("the hub did not answer")) })
    }

    fn local<'a>(&'a self, _: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(async { Ok(self.local.clone()) })
    }
}

#[tokio::test]
async fn a_launch_this_machine_holds_is_found_while_the_pool_cannot_answer() {
    let holders = Unreachable {
        local: Some("work".into()),
    };
    let found = launch_of(&holders, &FiringId::from("nightly")).await;
    assert_eq!(found.unwrap(), Some("work".into()));
}

#[tokio::test]
async fn a_launch_missing_here_fails_while_the_pool_cannot_answer() {
    let holders = Unreachable { local: None };
    let found = launch_of(&holders, &FiringId::from("nightly")).await;
    let error = found.unwrap_err().to_string();
    assert!(error.contains("did not answer"), "{error}");
}
