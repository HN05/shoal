use super::*;

#[test]
fn each_kind_has_its_own_prefix() {
    for kind in Kind::ALL {
        assert_eq!(Kind::of_prefix(kind.prefix()), Some(kind), "{kind}");
    }
}

#[test]
fn no_spelt_out_word_is_a_prefix() {
    for kind in Kind::ALL {
        for word in kind.long_words() {
            assert_eq!(Kind::of_prefix(word), None, "{word} spells {kind}");
            assert_eq!(Kind::spelt_out(word), Some(kind), "{word}");
        }
    }
}

#[test]
fn an_owner_is_numbered_across_the_hub() {
    for kind in Kind::ALL {
        if let Some(owner) = kind.owner() {
            assert_eq!(owner.owner(), None, "{kind}'s owner {owner}");
        }
    }
}
