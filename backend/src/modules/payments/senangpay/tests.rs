use super::*;
use crate::db::GatewayPaymentStatus;

fn test_order() -> Order {
    Order {
        id: 42,
        customer_name: "Aminah Binti Ali".to_string(),
        customer_email: "aminah@example.com".to_string(),
        customer_phone: "012 345 6789".to_string(),
        subtotal_cents: 12345,
        discount_cents: 0,
        tax_cents: 0,
        shipping_cents: 0,
        total_cents: 12345,
        fulfillment_status: "received".to_string(),
        fulfillment_method: "pickup".to_string(),
        channel: "web".to_string(),
        created_at: String::new(),
        items: Vec::new(),
        fulfillment_history: Vec::new(),
        applied_offers: Vec::new(),
    }
}

#[test]
fn payment_url_uses_sandbox_and_signed_exact_amount() {
    let config = SenangPayConfig::test_config();
    let order = test_order();
    let ref_id = provider_order_id(order.id).expect("provider order id");
    let url = build_payment_url(&config, &order, &ref_id).expect("URL should build");

    assert!(url.starts_with("https://sandbox.senangpay.my/payment/12345?"));
    assert!(url.contains("detail=Ekoway_Order_EKW-0000000042"));
    assert!(url.contains("amount=123.45"));
    assert!(url.contains("order_id=EKW-0000000042"));
    assert!(url.contains("name=Aminah+Binti+Ali"));
}

#[test]
fn callback_signature_must_match() {
    let config = SenangPayConfig::test_config();
    let signed = format!(
        "{}1EKW-00000000421234Payment_was_successful",
        config.secret_key
    );
    let callback = SenangPayCallback {
        status_id: "1".to_string(),
        order_id: "EKW-0000000042".to_string(),
        transaction_id: "1234".to_string(),
        message: "Payment_was_successful".to_string(),
        hash: config.sign(&signed),
    };

    assert!(config.verify_callback(&callback).is_ok());
    assert_eq!(parse_provider_order_id(&callback.order_id).unwrap(), 42);

    let mut altered = callback;
    altered.message = "Payment_failed".to_string();
    assert!(config.verify_callback(&altered).is_err());
}

/// Fixed-width 10-digit order references prevent boundary-recut shifts under senangPay's
/// separator-free concatenation: shifting digits between `order_id` and `transaction_id`
/// makes `order_id` fail fixed-width parsing even though the raw concatenated string matches.
#[test]
fn recut_boundary_shift_fails_fixed_width_reference() {
    let config = SenangPayConfig::test_config();
    let legit_hash = config.sign(&format!(
        "{}1EKW-00000000421234Payment_was_successful",
        config.secret_key
    ));
    let forged_order_id = "EKW-000000004";
    let forged = SenangPayCallback {
        status_id: "1".to_string(),
        order_id: forged_order_id.to_string(),
        transaction_id: "21234".to_string(),
        message: "Payment_was_successful".to_string(),
        hash: legit_hash,
    };
    assert!(parse_provider_order_id(&forged.order_id).is_err());
    assert!(parse_provider_order_id("EKW-42").is_err());
    assert_eq!(parse_provider_order_id("EKW-0000000004").unwrap(), 4);
}

#[test]
fn captured_events_require_a_wellformed_transaction_id() {
    let cases = [
        (GatewayPaymentStatus::Captured, "", false),
        (GatewayPaymentStatus::Captured, "txn_123.45", true),
        (GatewayPaymentStatus::Pending, "", true),
        (GatewayPaymentStatus::Failed, "", true),
        (GatewayPaymentStatus::Captured, "bad id with spaces", false),
    ];
    for (status, transaction_id, ok) in cases {
        assert_eq!(
            validate_transaction_fields(status, transaction_id, "note").is_ok(),
            ok,
            "transaction_id={transaction_id:?}"
        );
    }
    assert!(
        validate_transaction_fields(GatewayPaymentStatus::Captured, "txn", &"x".repeat(257))
            .is_err()
    );
}
