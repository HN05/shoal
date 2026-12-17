use super::{super::Secret, *};

pub(super) fn endpoints() -> Vec<Endpoint> {
    vec![Endpoint {
        port: 4100,
        secret: Secret("kept-secret".into()),
    }]
}

#[test]
fn the_store_keeps_the_endpoint_it_was_given_last() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    assert_eq!(kept(&tx.state()), None);
    let first = endpoints().remove(0);
    keep(tx, &first);
    let moved = Endpoint {
        port: 4200,
        ..first
    };
    keep(tx, &moved);
    assert_eq!(kept(&tx.state()), Some(moved));
    Ok(())
}
