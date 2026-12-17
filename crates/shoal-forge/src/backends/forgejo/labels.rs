use super::Forgejo;
use crate::conventions::labels::change::LabelWrites;

impl LabelWrites for Forgejo {
    fn renamed_label_field(&self) -> &'static str {
        "name"
    }
}
