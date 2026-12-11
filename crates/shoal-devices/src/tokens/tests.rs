use proptest::prelude::*;

use super::*;

fn device() -> DeviceId {
    DeviceId::from("6b1f0c2e-9d3a-4c6e-8f1a-2b3c4d5e6f70".to_owned())
}

proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    #[test]
    fn a_renewal_token_reads_back_as_issued_and_tagged(
        generation in any::<u64>(),
        nonce in "[0-9a-f]{1,64}",
        key in "[0-9a-f]{64}",
    ) {
        let key = super::key(&key);
        let issued = Renewal::issue(&device(), generation, &nonce, &key);
        let read = Renewal::read(&issued.token()).unwrap();
        prop_assert_eq!(&read, &issued);
        prop_assert!(read.tagged_by(&key));
    }
}

#[test]
fn only_the_key_that_tagged_a_renewal_token_proves_it() {
    let issued = Renewal::issue(&device(), 3, "ab", &key("one"));
    assert!(!issued.tagged_by(&key("two")));
    let text = issued.token().expose().replacen(".3.", ".2.", 1);
    let altered = Renewal::read(&RenewalToken::from(text)).unwrap();
    assert_eq!(altered.generation, 2);
    assert!(!altered.tagged_by(&key("one")));
}

#[test]
fn text_of_other_parts_reads_as_no_renewal_token() {
    for text in ["", "a.b.c", ".1.ab.cd", "d.x.ab.cd", "d.1.ab.cd.e"] {
        assert_eq!(
            Renewal::read(&RenewalToken::from(text.to_owned())),
            None,
            "{text}"
        );
    }
}

#[test]
fn a_token_s_hash_never_holds_the_token() {
    let hash = TokenHash::of("secret");
    assert_eq!(hash, TokenHash::of("secret"));
    assert_ne!(hash, TokenHash::of("secret2"));
    assert!(!hash.as_str().contains("secret"), "{}", hash.as_str());
}
