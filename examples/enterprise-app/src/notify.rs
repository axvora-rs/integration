use axvora_notifications::{Channel, Template, TemplateCatalog};

pub(crate) fn notification_catalog() -> TemplateCatalog {
    let mut catalog = TemplateCatalog::new();
    catalog.insert(
        Template::new(
            "order-approved",
            Channel::Email,
            "Order {{order_id}} for {{customer}} is approved.",
        )
        .with_subject("Order {{order_id}} approved"),
    );
    catalog
}
