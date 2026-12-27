use super::*;

type Deadline = super::Deadline<1>;

#[test]
fn storage_arithmetic_and_retained_charges_fail_closed() {
    let mut stage = Session::new();
    let budget = Budget::arm(&mut stage, Deadline::start().unwrap()).unwrap();
    let baseline = stage.checkpoint_memory_proxy_bytes().unwrap();
    assert_eq!(budget.vec::<u64>(usize::MAX), Err(MEMORY));
    assert_eq!(budget.table::<u8>(usize::MAX), Err(MEMORY));
    assert_eq!(budget.charge(usize::MAX), Err(MEMORY));
    budget.charge(MAX_STAGED - baseline).unwrap();
    assert_eq!(budget.charge(1), Err(MEMORY));
    budget.derived(MAX_STAGED - baseline).unwrap();
    assert_eq!(budget.check_stage(&stage), Ok(()));
    budget.derived(1).unwrap();
    assert_eq!(budget.check_stage(&stage), Err(MEMORY));
    assert_eq!(budget.derived(usize::MAX), Err(MEMORY));
}

#[test]
fn vector_growth_leaves_room_for_the_old_buffer_until_reallocation_succeeds() {
    let mut stage = Session::new();
    let mut budget = Budget::arm(&mut stage, Deadline::start().unwrap()).unwrap();
    let baseline = budget.allocated.get();
    let mut values = budget.vec(4).unwrap();
    values.extend([0u8; 4]);
    budget.limit = baseline + 4 + 8 - 1;
    assert_eq!(budget.push(&mut values, 1), Err(MEMORY));
    assert_eq!(values, [0; 4]);
    budget.limit += 1;
    budget.push(&mut values, 1).unwrap();
    assert_eq!(budget.allocated.get(), baseline + 8);
}

#[test]
fn production_deadline_is_two_seconds_from_entry() {
    use std::time::{Duration, Instant};
    let two = Duration::from_secs(2);
    let before = Instant::now();
    let deadline = Deadline::start().unwrap();
    assert!(before + two <= deadline.until);
    assert!(deadline.until <= Instant::now() + two);
}
