//! Golden collection tests: evaluate a fixture, compare `repr` of the result.

use std::fs;
use std::path::PathBuf;

use langsam::Vm;

fn collections_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/coll")
}

#[test]
fn golden_collections() {
    let dir = collections_dir();
    let mut checked = 0;
    for entry in fs::read_dir(&dir).expect("read collection fixtures") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("l") {
            continue;
        }
        let expected_path = path.with_extension("expected");
        let source = fs::read_to_string(&path).expect("read fixture");
        let expected = fs::read_to_string(&expected_path)
            .unwrap_or_else(|_| panic!("missing expected file for {}", path.display()));

        let mut vm = Vm::new();
        let value = vm
            .eval_str(&source)
            .unwrap_or_else(|err| panic!("failed to run {}: {err}", path.display()));
        let actual = vm.repr(value);

        assert_eq!(
            actual.trim(),
            expected.trim(),
            "result mismatch for {}",
            path.display()
        );
        checked += 1;
    }
    assert!(
        checked >= 4,
        "expected several collection fixtures, found {checked}"
    );
}
