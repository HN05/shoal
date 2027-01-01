use shoal_ids::repository_ids::RepositoryId;
use std::{collections::HashMap, time::Duration};

use futures_util::future::BoxFuture;
use shoal_interface_derive::interface;

#[interface]
pub trait Retention: Send + Sync {
    fn of<'a>(&'a self, repository: Option<&'a RepositoryId>) -> BoxFuture<'a, Duration>;
}

pub struct Periods<'a> {
    retention: &'a dyn Retention,
    read: HashMap<Option<RepositoryId>, Duration>,
}

impl<'a> Periods<'a> {
    pub fn new(retention: &'a dyn Retention) -> Self {
        Self {
            retention,
            read: HashMap::new(),
        }
    }

    pub async fn of(&mut self, repository: Option<&RepositoryId>) -> Duration {
        if let Some(period) = self.read.get(&repository.cloned()) {
            return *period;
        }
        let period = self.retention.of(repository).await;
        self.read.insert(repository.cloned(), period);
        period
    }
}
