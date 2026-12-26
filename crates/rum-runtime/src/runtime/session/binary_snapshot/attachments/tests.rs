use super::*;

#[test]
fn all_wire_masks_accept_exactly_the_normalized_hold_combinations() {
    // Every u16 bit is assigned in v1, including SubValuesHoldAll at 15.
    // Pin that inventory independently of the reconstruction algorithm.
    use crate::runtime::Attribute::*;
    let wire = [
        HoldAllComplete,
        HoldAll,
        HoldFirst,
        HoldRest,
        SequenceHold,
        Listable,
        NumericFunction,
        Orderless,
        Flat,
        OneIdentity,
        Protected,
        ReadProtected,
        Temporary,
        NonThreadable,
        NHoldAll,
        SubValuesHoldAll,
    ];
    assert_eq!(wire.len(), u16::BITS as usize);
    for (bit, attr) in wire.into_iter().enumerate() {
        assert_eq!(
            attributes(1 << bit).unwrap(),
            AttributeSet::from_attribute(attr)
        );
    }
    for bits in 0..=u16::MAX {
        let canonical = (bits & 0b1110).count_ones() <= 1;
        match attributes(bits) {
            Ok(set) => {
                assert!(canonical, "accepted {bits:#06x}");
                assert_eq!(mask(set), bits);
            }
            Err(error) => {
                assert!(!canonical, "rejected {bits:#06x}");
                assert_eq!(error, "invalid attribute mask");
            }
        }
    }
}
