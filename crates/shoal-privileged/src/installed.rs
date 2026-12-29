//! The operations of this build, of which there are none yet.
use serde::{Deserialize, Serialize};
use shoal_privileged_protocol::{OperationStatus, RunId};

use crate::operations::{Operations, Performed, User};

pub struct Installed;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grants {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Plan {}

#[derive(Debug, Serialize, Deserialize)]
pub enum Record {}

impl Operations for Installed {
    type Grants = Grants;
    type Request = Request;
    type Plan = Plan;
    type Record = Record;

    fn status(&self, Grants {}: &Grants) -> Vec<OperationStatus> {
        Vec::new()
    }

    fn plan(&self, _: &User<Self>, _: &RunId, request: &Request) -> Result<Plan, String> {
        match *request {}
    }

    fn perform(&self, _: &User<Self>, plan: &Plan) -> Performed<Record> {
        match *plan {}
    }

    fn adds_record(&self, plan: &Plan) -> bool {
        match *plan {}
    }

    fn obliges(&self, record: &Record) -> bool {
        match *record {}
    }
}
