#[test]
fn original_prepared_target_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C2",
        rum_runtime::kernel_api::vm_prepared::FAMILY,
        include_str!("inventory/vm-prepared-c2.tsv"),
        (24, 36, 41, 205),
    );
}
