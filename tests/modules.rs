//! Module loading and `ns :require` tests (P13, D10).

use std::fs;
use std::path::PathBuf;

use langsam::{Error, Vm};

const MATH: &str = "\
(defn square [x] (* x x))
(defn cube [x] (* x (square x)))
";

const STRINGS: &str = "\
(defn shout [s] (str s \"!\"))
";

fn vm_with_modules() -> Vm {
    let mut vm = Vm::new();
    vm.register_module("test.math", MATH);
    vm.register_module("test.strings", STRINGS);
    vm
}

#[test]
fn golden_module_script() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/modules");
    let source = fs::read_to_string(dir.join("app.l")).expect("read app.l");
    let expected = fs::read_to_string(dir.join("app.expected")).expect("read app.expected");

    let mut vm = vm_with_modules();
    let value = vm.eval_str(&source).expect("run module script");
    assert_eq!(vm.repr(value).trim(), expected.trim());
}

#[test]
fn require_returns_a_cached_namespace() {
    let mut vm = vm_with_modules();
    let same = vm
        .eval_str("(do (def a (require 'test.math)) (def b (require 'test.math)) (= a b))")
        .expect("require twice");
    assert_eq!(vm.repr(same), "true");
}

#[test]
fn require_once_does_not_rerun_the_module() {
    // The module increments a Var it defines; a second require must not run it
    // again.
    let mut vm = Vm::new();
    vm.register_module("counter", "(def loads (+ (or loads 0) 1))");
    let value = vm
        .eval_str("(do (require 'counter) (require 'counter) (eval 'loads 'counter))")
        .expect("require counter");
    assert_eq!(vm.repr(value), "1");
}

#[test]
fn cyclic_require_is_an_error() {
    let mut vm = Vm::new();
    vm.register_module("cycle.a", "(require 'cycle.b)");
    vm.register_module("cycle.b", "(require 'cycle.a)");
    let err = vm.eval_str("(require 'cycle.a)").unwrap_err();
    assert_eq!(err.kind(), "require");
    assert!(
        err.to_string().contains("cyclic"),
        "expected a cycle error, got: {err}"
    );
}

#[test]
fn missing_module_is_a_require_error() {
    let mut vm = Vm::new();
    let err = vm.eval_str("(require 'no.such.module)").unwrap_err();
    assert_eq!(err.kind(), "require");
    assert!(err.to_string().contains("module not found"));
}

fn eval_repr(vm: &mut Vm, source: &str) -> String {
    let value = vm
        .eval_str(source)
        .unwrap_or_else(|err| panic!("{source}: {err}"));
    vm.repr(value)
}

#[test]
fn as_refer_and_rename_install_bindings() {
    let mut vm = vm_with_modules();
    assert_eq!(
        eval_repr(
            &mut vm,
            "(ns one (:require [test.math :as m])) (m/square 5)"
        ),
        "25"
    );

    let mut vm = vm_with_modules();
    assert_eq!(
        eval_repr(
            &mut vm,
            "(ns two (:require [test.math :refer [square]])) (square 6)"
        ),
        "36"
    );

    let mut vm = vm_with_modules();
    assert_eq!(
        eval_repr(
            &mut vm,
            "(ns three (:require [test.math :rename {square sq}])) (sq 7)"
        ),
        "49"
    );
}

#[test]
fn programmatic_namespace_ops() {
    let mut vm = vm_with_modules();
    // Evaluation advances by top-level form, so `in-ns`/`alias`/`refer` affect
    // the forms that follow within a single source (C-like, P13).
    let value = vm
        .eval_str(
            "(require 'test.math)\n\
             (in-ns 'prog)\n\
             (alias 'm 'test.math)\n\
             (refer 'test.math 'square)\n\
             (list (m/cube 2) (square 3))",
        )
        .expect("programmatic ops");
    assert_eq!(vm.repr(value), "(8 9)");
}

#[test]
fn evaluation_advances_by_top_level_form() {
    let mut vm = Vm::new();
    // `in-ns` takes effect before the following top-level form is compiled.
    let value = vm
        .eval_str("(in-ns 'step) (defn here [] :here) (here)")
        .expect("per-form eval");
    assert_eq!(vm.repr(value), ":here");
    assert_eq!(vm.namespace_name(vm.current_namespace()), "step");
}

#[test]
fn core_library_is_loaded_at_startup() {
    let mut vm = Vm::new();
    let value = vm
        .eval_str("(list (when true :yes) (-> 5 (+ 1)) (count [1 2 3]))")
        .expect("core surface");
    assert_eq!(vm.repr(value), "(:yes 6 3)");
}

#[test]
fn incomplete_input_is_reported_distinctly() {
    let mut vm = Vm::new();
    assert!(matches!(vm.read_all("(+ 1"), Err(Error::Incomplete)));
}
