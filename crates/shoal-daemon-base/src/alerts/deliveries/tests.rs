use super::*;

/// A delivery as its record keeps it.
pub(super) fn deliveries() -> Vec<Delivered> {
    vec![Delivered {
        delivery: DeliveryId::from("laptop:7"),
        alert_id: 1,
    }]
}
