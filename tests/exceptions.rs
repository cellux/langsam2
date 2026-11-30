//! Golden exception/`finally`/`eval` tests (P12).
//!
//! Each fixture under `tests/scripts/exception/` is evaluated and its `repr`
//! compared against the `.expected` file.

use std::fs;
use std::path::PathBuf;

use langsam::Vm;

fn exception_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/exception")
}

#[test]
fn golden_exceptions() {
    let dir = exception_dir();
    let mut checked = 0;
    for entry in fs::read_dir(&dir).expect("read exception fixtures") {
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
        checked >= 6,
        "expected several exception fixtures, found {checked}"
    );
}
