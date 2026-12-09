//! `Secret` has no `Serialize`: it can't be sent or saved by accident.

#[test]
fn secret_is_not_serialize() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/secret_serialize.rs");
}
