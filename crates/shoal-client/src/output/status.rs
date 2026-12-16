use crate::output::{daemon::Status, one_of};
use shoal_protocol::model::FoundSpace;

one_of! {
    #[expect(clippy::large_enum_variant, reason = "a command prints one of them once")]
    pub enum Statuses {
        Found(Vec<FoundSpace>),
        Lines(shoal_protocol::status_lines::StatusLines),
        Shoal(Status),
    }
}
