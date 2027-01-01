use super::*;

pub(super) fn deliveries() -> Vec<Delivered> {
    vec![Delivered {
        delivery: DeliveryId::from("laptop:7"),
        alert_id: 1,
    }]
}
