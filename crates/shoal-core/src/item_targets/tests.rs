use super::*;
use shoal_ids::space_ids::SpaceNumber;

fn checkout() -> ItemContext {
    ItemContext::Checkout(RepositoryId::from("checkout"))
}

fn space(number: u32) -> SpaceSelector {
    SpaceSelector::Number(SpaceNumber::new(number))
}

fn chat() -> Caller {
    Caller::ChatOutsideRepositories { chat: space(9) }
}

fn registered() -> RepositoryId {
    RepositoryId::from("registered")
}

#[test]
fn a_registered_repository_acts_from_its_checkout_except_for_a_scoped_caller() {
    let own = Some(ItemContext::space(space(4)));
    let user = Caller::User {
        current: own.clone(),
    };
    let scoped = Caller::Scoped {
        current: own.clone(),
    };

    let in_checkout = Some(ItemContext::Checkout(registered()));
    assert_eq!(user.registered_context(registered()), in_checkout);
    assert_eq!(chat().registered_context(registered()), in_checkout);
    assert_eq!(scoped.registered_context(registered()), own);
}

#[test]
fn a_chat_outside_repositories_prefers_the_items_checkout_to_itself() {
    let place = chat().item_place();

    let otherwise = Some(ItemContext::space(space(9)));
    assert_eq!(place, ItemPlace::ItemCheckout { otherwise });
}

#[test]
fn other_callers_prefer_where_they_run_to_the_items_checkout() {
    let user = Caller::User {
        current: Some(checkout()),
    };
    let lost = Caller::Scoped { current: None };

    assert_eq!(user.item_place(), ItemPlace::Known(checkout()));
    let otherwise = None;
    assert_eq!(lost.item_place(), ItemPlace::ItemCheckout { otherwise });
}
