use super::GitLab;
use crate::conventions::labels::change::LabelWrites;
use shoal_forge_types::raw::HttpMethod;

impl LabelWrites for GitLab {
    fn label_edit_method(&self) -> HttpMethod {
        HttpMethod::Put
    }
}
