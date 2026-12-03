//! What the inventories of this user's processes remember between them.
use super::{owners::Owners, platform::Subreaper};
use std::sync::Arc;

/// What inventories remember between them: who owned the processes they
/// attributed, and what adopts this user's orphans. The daemon keeps one for
/// its life, which every inventory it takes consults and updates; a clone
/// shares it.
#[derive(Clone, Default)]
pub struct Inventories(pub(super) Arc<Memory>);

#[derive(Default)]
pub(super) struct Memory {
    pub(super) owners: Owners,
    /// Inventories that update the memory take turns, so each one lists and
    /// reads processes after every reading recorded before it.
    pub(super) turn: Arc<tokio::sync::Mutex<()>>,
    pub(super) subreaper: Subreaper,
}
