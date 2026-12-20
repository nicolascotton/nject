//! The READMEs of the repository, of `nject` and of `nject-macro` are the same text, which
//! crates.io and docs.rs show for the packages: there, its links go to the repository, at the tag
//! of the release.

use std::path::{Path, PathBuf};

const REPOSITORY: &str = "https://github.com/nicolascotton/nject";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A link definition of the repository's README (ex: `[guide]: nject/docs/guide.md`), as the
/// packages' write it: to the repository, at the tag `tag`. Other lines stay as they are.
fn at_tag(line: &str, tag: &str) -> String {
    let Some((label, target)) = line.split_once("]: ") else {
        return line.to_owned();
    };
    if !label.starts_with('[') || target.contains("://") {
        return line.to_owned();
    }
    // GitHub shows a directory under `tree`, and a file under `blob`.
    let kind = if root().join(target).is_dir() {
        "tree"
    } else {
        "blob"
    };
    format!("{label}]: {REPOSITORY}/{kind}/{tag}/{target}")
}

#[test]
fn the_packages_should_have_the_same_readme() {
    assert!(
        read("nject/README.md") == read("nject-macro/README.md"),
        "nject-macro/README.md differs from nject/README.md"
    );
}

#[test]
fn a_package_readme_should_be_the_repository_readme_linking_to_the_release_tag() {
    let tag = concat!("v", env!("CARGO_PKG_VERSION"));
    let repository = read("README.md");
    let package = read("nject/README.md");
    let expected = repository.lines().map(|line| at_tag(line, tag));

    for (number, (line, expected)) in (1..).zip(package.lines().zip(expected)) {
        assert_eq!(line, expected, "nject/README.md, line {number}");
    }
    assert_eq!(
        package.lines().count(),
        repository.lines().count(),
        "nject/README.md and README.md have different numbers of lines"
    );
}
