use anyhow::Result;

use super::GitHub;
use crate::{
    items::reaction::{Listed, Reactions},
    transport::api::Request,
};
use shoal_forge_types::raw::HttpMethod;

impl Reactions for GitHub {
    fn remove_reaction(&self, endpoint: String, own: &Listed) -> Result<Request> {
        let id = own.number()?;
        Ok(Request::new(
            HttpMethod::Delete,
            format!("{endpoint}/{id}"),
            None,
        ))
    }
}
