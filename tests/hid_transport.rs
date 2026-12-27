#[allow(dead_code)]
#[path = "../src/hid.rs"]
mod hid;
#[allow(dead_code)]
#[path = "../src/packets.rs"]
mod packets;

use hid::*;

fn interface(product_id: u32, registry_id: u64) -> Interface {
    Interface {
        manufacturer: "Glorious".into(),
        product: "Model D- Wireless".into(),
        vendor_id: GLORIOUS_VENDOR_ID,
        product_id,
        usage_page: 0xFFFF,
        usage: 0,
        input_size: 0,
        output_size: 0,
        feature_size: 64,
        registry_id,
        transport: "USB".into(),
    }
}

#[test]
fn cable_precedes_receiver_regardless_of_order_or_registry_id() {
    let cable = interface(GLORIOUS_CABLE_ID, 100);
    let receiver = interface(GLORIOUS_RECEIVER_ID, 1);
    for interfaces in [
        vec![receiver.clone(), cable.clone()],
        vec![cable.clone(), receiver.clone()],
    ] {
        assert_eq!(preferred_mouse_interface(&interfaces), Some(&cable));
    }
    assert_eq!(
        preferred_mouse_interface(std::slice::from_ref(&receiver)),
        Some(&receiver)
    );
    assert!(preferred_mouse_interface(&[]).is_none());
}

#[test]
fn exact_identity_usage_and_feature_length_are_mandatory() {
    let valid = interface(GLORIOUS_CABLE_ID, 1);
    assert!(valid.is_glorious_vendor_interface());
    let mut invalid = Vec::new();
    for vendor_id in [0, 0x3367, 0x258B, u32::MAX] {
        invalid.push(Interface {
            vendor_id,
            ..valid.clone()
        });
    }
    for product_id in [0, 0x2013, 0x2015, 0x2024, 0x2026, u32::MAX] {
        invalid.push(Interface {
            product_id,
            ..valid.clone()
        });
    }
    for usage_page in [0, 1, 0xFF00, 0xFF01, 0xFFFE, 0x1FFFF] {
        invalid.push(Interface {
            usage_page,
            ..valid.clone()
        });
    }
    for usage in [1, 2, 0xFFFF, u32::MAX] {
        invalid.push(Interface {
            usage,
            ..valid.clone()
        });
    }
    for feature_size in [0, 1, 63, 65, 4096, usize::MAX] {
        invalid.push(Interface {
            feature_size,
            ..valid.clone()
        });
    }
    invalid.push(Interface {
        registry_id: 0,
        ..valid.clone()
    });
    for transport in ["", "Bluetooth", "Virtual", "usb", "USB "] {
        invalid.push(Interface {
            transport: transport.into(),
            ..valid.clone()
        });
    }
    assert!(
        invalid
            .iter()
            .all(|info| !info.is_glorious_vendor_interface())
    );
    assert!(preferred_mouse_interface(&invalid).is_none());
}

#[test]
fn receiver_is_selected_when_cable_has_wrong_collection() {
    let receiver = interface(GLORIOUS_RECEIVER_ID, 9);
    let mut wrong_cable = interface(GLORIOUS_CABLE_ID, 1);
    wrong_cable.usage_page = 1;
    let interfaces = vec![wrong_cable, receiver.clone()];
    assert_eq!(preferred_mouse_interface(&interfaces), Some(&receiver));
}

#[test]
fn selection_is_stable_and_retry_spacing_is_fixed() {
    let later = interface(GLORIOUS_CABLE_ID, 20);
    let earlier = interface(GLORIOUS_CABLE_ID, 10);
    assert_eq!(
        preferred_mouse_interface(&[later, earlier.clone()]),
        Some(&earlier)
    );
    assert_eq!(INTER_PACKET_DELAY, std::time::Duration::from_millis(50));
    assert_eq!(QUERY_ATTEMPTS, 5);
    assert_eq!(REPORT_COMPLETION_LIMIT, std::time::Duration::from_secs(1));
    assert_eq!(SESSION_LIMIT, std::time::Duration::from_secs(5));
}

#[test]
fn virtual_or_missing_identity_never_preempts_a_physical_receiver() {
    let receiver = interface(GLORIOUS_RECEIVER_ID, 9);
    let mut virtual_cable = interface(GLORIOUS_CABLE_ID, 1);
    virtual_cable.transport = "Virtual".into();
    let mut missing_identity = interface(GLORIOUS_CABLE_ID, 0);
    missing_identity.manufacturer.clear();
    assert_eq!(
        preferred_mouse_interface(&[virtual_cable, missing_identity, receiver.clone()]),
        Some(&receiver)
    );
}
