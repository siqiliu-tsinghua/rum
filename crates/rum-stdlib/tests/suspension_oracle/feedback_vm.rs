#[test]
fn original_feedback_descriptors_agree_across_engines() {
    super::vm_family::compare_family(
        "C1",
        rum_runtime::kernel_api::vm_feedback::FAMILY,
        include_str!("inventory/vm-feedback-c1.tsv"),
        (25, 29, 36, 193),
    );
}
