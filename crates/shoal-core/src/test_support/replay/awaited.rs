use std::{collections::BTreeMap, path::Path};

use anyhow::{Context, Result};
use futures_util::future::LocalBoxFuture;
use serde::{Serialize, de::DeserializeOwned};

use super::{Picks, Position, Replayed, compare, entry, steps, traces};

pub type AwaitedAction<C> = for<'a> fn(&'a mut C, &'a Picks) -> LocalBoxFuture<'a, Result<()>>;
type Start<C> = fn() -> LocalBoxFuture<'static, Result<C>>;
type Observe<C, S> = for<'a> fn(&'a C) -> LocalBoxFuture<'a, Result<S>>;

/// [`Replay`](super::Replay) for code whose steps are futures, such as a
/// temporary daemon's services, which run on the runtime of the test that
/// awaits the replay.
pub struct AwaitedReplay<C, S> {
    start: Start<C>,
    observe: Observe<C, S>,
    actions: BTreeMap<&'static str, AwaitedAction<C>>,
}

impl<C, S> AwaitedReplay<C, S>
where
    S: DeserializeOwned + Serialize + PartialEq,
{
    pub fn new(
        start: Start<C>,
        observe: Observe<C, S>,
        actions: impl IntoIterator<Item = (&'static str, AwaitedAction<C>)>,
    ) -> Self {
        Self {
            start,
            observe,
            actions: actions.into_iter().collect(),
        }
    }

    pub async fn corpus(&self, dir: &Path) -> Result<Replayed> {
        let replayed = self.dir(dir).await?;
        replayed.covers(self.actions.keys())?;
        Ok(replayed)
    }

    pub async fn dir(&self, dir: &Path) -> Result<Replayed> {
        let mut replayed = Replayed::default();
        for (name, text) in traces(dir)? {
            replayed.add(self.trace(&name, &text).await?);
        }
        Ok(replayed)
    }

    /// Each trace starts its code anew.
    pub async fn trace(&self, name: &str, text: &str) -> Result<Replayed> {
        let steps = steps(name, text)?;
        let mut code = (self.start)().await?;
        let mut replayed = Replayed::default();
        for (index, step) in steps.iter().enumerate() {
            let at = Position::of(name, index, step);
            let (action, take) = entry(&self.actions, &at)?;
            (take(&mut code, &step.picks).await)
                .with_context(|| format!("{at}: the code refused"))?;
            let observed = (self.observe)(&code).await;
            compare(
                &at,
                observed.with_context(|| format!("{at}: cannot read the code"))?,
                step,
            )?;
            replayed.count(action);
        }
        Ok(replayed)
    }
}

#[cfg(test)]
mod tests;
