use super::*;

#[test]
fn each_child_gets_other_cores_as_far_as_they_go() {
    let allowed = [0, 1, 2, 5, 7];
    assert_eq!(picked(&allowed, 2, 0), [7, 5]);
    assert_eq!(picked(&allowed, 2, 2), [2, 1]);
    assert_eq!(picked(&allowed, 2, 4), [0, 7]);
    assert_eq!(picked(&allowed, 4, 9), [0, 7, 5, 2]);
}

#[test]
fn a_child_that_may_use_all_there_are_is_not_held_to_any() {
    assert!(picked(&[0, 1], 2, 0).is_empty());
    assert!(picked(&[0, 1], 9, 1).is_empty());
    assert!(picked(&[], 1, 0).is_empty());
    assert!(for_child(0).is_empty());
}
