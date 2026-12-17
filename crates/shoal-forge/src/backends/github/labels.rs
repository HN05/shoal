use super::GitHub;
use crate::{conventions::labels::change::LabelWrites, transport::api::encode};
use shoal_forge_types::conventions::labels::{Identified, change::LabelColor};

impl LabelWrites for GitHub {
    fn label_color(&self, color: &LabelColor) -> String {
        color.digits().to_owned()
    }

    /// GitHub names a label in its path by its name.
    fn label_path(&self, label: &Identified) -> String {
        format!("labels/{}", encode(&label.label.name, false))
    }
}
