use shoal_protocol::surfaces::Surface;

use super::Offer;

#[test]
fn choices_offer_one_button_each_marking_the_recommended() {
    let choices = vec!["Rebase".to_owned(), "Merge".to_owned()];
    let offer = Offer::Choices {
        choices: choices.clone(),
        recommend: Some("1".into()),
        reason: None,
    };

    assert_eq!(
        Surface::from(offer),
        Surface::choices(&choices, Some("1"), None)
    );
}
