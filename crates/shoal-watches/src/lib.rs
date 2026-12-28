//! Saved watches: what each space keeps following, what each watch last saw
//! of every entity, and the changes the space has yet to hear of, as
//! `docs/design/watches.md` describes them.
use std::sync::Arc;

use shoal_daemon_base::gates::Gates;
use shoal_daemon_base::slow_record::SlowRecord;
use shoal_store::Store;

mod carry;
pub mod daemon;
mod deliver;
mod evaluate;
pub mod facts;
mod follow;
mod followed;
pub mod identity;
mod keep;
pub mod logs;
mod manage;
mod migrations;
pub mod observe;
mod records;
#[cfg(test)]
mod specs;
#[cfg(test)]
mod stand_in;
mod tell;
pub mod turns;

pub use carry::{heard_so_far, keep, pack, reopen, restore, unpack};
pub use deliver::suspend;
pub use migrations::SCHEMA;
pub use records::{Member, Position};

pub struct Watches {
    store: Store,
    gates: Arc<Gates>,
    slow_record: Arc<SlowRecord>,
    records: Arc<dyn daemon::Records>,
}

impl Watches {
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        records: Arc<dyn daemon::Records>,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            records,
        }
    }
}
