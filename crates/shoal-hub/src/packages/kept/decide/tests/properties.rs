//! Rules the decisions over the packages the hub keeps hold for every
//! input.
use proptest::{option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_ids::member_ids::MemberId;

use super::super::{Change, KeptPackage, KeptState, arrived, keeps};
use crate::time::UnixTime;

fn machine() -> impl Strategy<Value = MemberId> {
    prop_oneof![Just("laptop"), Just("desk")].prop_map(|id| MemberId::from(id.to_owned()))
}

fn state() -> impl Strategy<Value = KeptState> {
    prop_oneof![Just(KeptState::Kept), Just(KeptState::HandedOver)]
}

fn package() -> impl Strategy<Value = KeptPackage> {
    (machine(), 0..100_i64).prop_map(|(member, built_at)| KeptPackage {
        member,
        built_at: UnixTime::from_seconds(built_at),
        size: 1,
        kept_at: UnixTime::from_seconds(built_at),
        within: None,
        start: None,
    })
}

proptest! {
    #![proptest_config(config())]

    /// The hub never keeps a package of a space its directory lists under
    /// another machine or none, whatever state the package is in: so no
    /// package outlives its space's move, takeover or end.
    #[test]
    fn no_package_outlives_its_space_s_listing(
        state in state(),
        kept in package(),
        owner in option::of(machine()),
    ) {
        let listed = owner.as_ref() == Some(&kept.member);
        prop_assert_eq!(keeps(state, &kept, Change::Listed(owner.as_ref())), listed);
    }

    /// A package that arrives twice, as when its machine sends it again
    /// after a lost answer, takes the state the first one took.
    #[test]
    fn a_repeated_package_takes_the_state_it_took(
        before in option::of((state(), package())),
        sent in package(),
        handed_over in any::<bool>(),
    ) {
        let before = before.as_ref().map(|(state, kept)| (*state, kept));
        let sent_by = (&sent.member, sent.built_at);
        if let Ok(once) = arrived(before, sent_by, handed_over) {
            let again = arrived(Some((once, &sent)), sent_by, handed_over);
            prop_assert_eq!(again.ok(), Some(once));
        }
    }
}
