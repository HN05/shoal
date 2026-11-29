//! The columns of a new workspace's row that hold its head and checkout, as
//! the store's workspace mapper reads them back.
use shoal_refs::{BranchName, CommitId};
use shoal_store::MadeForRecord;
use shoal_store::records::Json;

use crate::model::{Checkout, Head};
use crate::store;

pub(super) fn checkout_columns(
    checkout: &Checkout,
) -> (Option<&CommitId>, Option<&str>, Option<String>) {
    let base = checkout.base();
    (
        base.map(|base| &base.commit),
        base.and_then(|base| base.reference.as_deref()),
        (checkout.git_dir()).and_then(|path| path.to_str().map(str::to_owned)),
    )
}

pub(super) fn head_columns(
    head: &Head,
) -> (
    Option<&BranchName>,
    Option<&CommitId>,
    Option<Json<MadeForRecord>>,
) {
    match head {
        Head::Branch(branch) => (Some(branch), None, None),
        Head::Commit(at) => (
            None,
            Some(&at.commit),
            store::made_for_column(at.made_for.as_ref()),
        ),
    }
}
