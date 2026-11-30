//! Runs the literate core test (`tests/core_test.l`) as part of the suite.
//!
//! The file is one script; this harness evaluates it form by form so a failure
//! reports the offending top-level form. It roots the pre-read forms because a
//! `(gc)` in one form must not collect the forms still to come.

use langsam::{Value, Vm};

#[test]
fn literate_core_test() {
    let source = include_str!("core_test.l");
    let mut vm = Vm::new();
    let forms = vm.read_all(source).expect("core_test.l must read");
    assert!(!forms.is_empty(), "core_test.l must contain forms");

    // Keep every pending form alive across any `(gc)` they perform.
    for &form in &forms {
        vm.push_root(form);
    }

    let mut last = Value::NIL;
    for (index, form) in forms.iter().enumerate() {
        match vm.eval_forms(&[*form]) {
            Ok(value) => last = value,
            Err(err) => panic!(
                "core_test.l form {} failed: {err}\n  form: {}",
                index + 1,
                vm.repr(*form)
            ),
        }
    }

    assert_eq!(vm.repr(last), ":core-test-passed");
}
