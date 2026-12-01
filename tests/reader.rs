//! Golden tests for the reader: read a fixture, `repr` each form, compare.

use std::fs;
use std::path::PathBuf;

use langsam::Vm;

fn reader_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/reader")
}

#[test]
fn golden_reader_files() {
    let dir = reader_dir();
    let mut checked = 0;
    for entry in fs::read_dir(&dir).expect("read reader fixtures") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("l") {
            continue;
        }
        let expected_path = path.with_extension("expected");
        let source = fs::read_to_string(&path).expect("read fixture");
        let expected = fs::read_to_string(&expected_path)
            .unwrap_or_else(|_| panic!("missing expected file for {}", path.display()));

        let mut vm = Vm::new();
        let forms = vm
            .read_all(&source)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        let actual = forms
            .iter()
            .map(|form| vm.repr(*form))
            .collect::<Vec<_>>()
            .join("\n");

        assert_eq!(
            actual.trim(),
            expected.trim(),
            "repr mismatch for {}",
            path.display()
        );
        checked += 1;
    }
    assert!(
        checked >= 4,
        "expected several reader fixtures, found {checked}"
    );
}
