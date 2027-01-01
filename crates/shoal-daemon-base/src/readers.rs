use shoal_ids::space_ids::SpaceId;
use shoal_selectors::Reader;
use shoal_store::State;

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
