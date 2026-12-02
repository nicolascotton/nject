#![cfg_attr(
    feature = "type-id-iteration",
    feature(gca_min_const_items, gca_const_items),
    allow(incomplete_features)
)]
/// Checks the compile errors reported to users. To update the expected outputs after a
/// change (or a new Rust release), run `TRYBUILD=overwrite cargo test --test ui`.
#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    // The `type-id-iteration` feature needs the `gca_min_const_items` and `gca_const_items` features in the crates using it: its
    // cases enable it, and the other cases would only report it missing.
    #[cfg(not(feature = "type-id-iteration"))]
    t.compile_fail("tests/ui/*.rs");
    #[cfg(feature = "type-id-iteration")]
    t.compile_fail("tests/ui_type_id/*.rs");
}
