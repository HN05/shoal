//! How a space numbers the entities it reads.
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Reader;
use shoal_store::State;

/// The numbering of the space `space`, from its number and its
/// repository's; whole selectors for none, the user or a space this
/// machine does not keep.
pub fn reader_of(state: &State, space: Option<&SpaceId>) -> Reader {
    let Some(named) = space.and_then(|id| shoal_store::spaces::named(state, id)) else {
        return Reader::default();
    };
    let repository = (named.repository)
        .and_then(|id| shoal_store::repositories::repository(state, &id))
        .map(|repository| repository.number);
    Reader {
        repository,
        space: named.number,
    }
}
