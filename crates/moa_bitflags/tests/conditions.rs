//! 条件编译、空掩码和宏卫生性的回归测试。

#[path = "support/conditions.rs"]
mod scenarios;

#[test]
fn disabled_flags_do_not_contribute_known_bits() {
    scenarios::flag_conditions();
}

#[test]
fn type_conditions_cover_all_implementations() {
    scenarios::type_conditions();
}

#[test]
fn empty_and_disabled_definitions_have_no_known_bits() {
    scenarios::empty_conditions();
}

#[test]
fn expansion_preserves_caller_names() {
    scenarios::caller_names();
    scenarios::no_prelude();
}

#[test]
fn expansion_preserves_imported_constant_names() {
    scenarios::imported_constant_names();
}
