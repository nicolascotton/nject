/// Checks the compile errors reported to users. To update the expected outputs after a
/// change (or a new Rust nightly), run `TRYBUILD=overwrite cargo test --test ui`.
#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/ui/*.rs");
    #[cfg(feature = "messaging")]
    t.compile_fail("tests/ui/messaging/*.rs");
    #[cfg(not(feature = "messaging"))]
    t.compile_fail("tests/ui/without_messaging/*.rs");
}
