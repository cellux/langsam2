//! Golden tests for the P14 library facilities: multimethods, hierarchies,
//! schemas, and `OrderedMap`.

use std::fs;
use std::path::PathBuf;

use langsam::Vm;

fn p14_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/scripts/p14")
}

#[test]
fn golden_p14_facilities() {
    let dir = p14_dir();
    let mut checked = 0;
    for entry in fs::read_dir(&dir).expect("read p14 fixtures") {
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
    assert!(checked >= 5, "expected several p14 fixtures, found {checked}");
}

fn eval_repr(vm: &mut Vm, source: &str) -> String {
    let value = vm
        .eval_str(source)
        .unwrap_or_else(|err| panic!("{source}: {err}"));
    vm.repr(value)
}

#[test]
fn hierarchy_isa_covers_types_and_values() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(def h (make-hierarchy)) \
         (derive h :dog :animal) \
         (derive h :animal :creature) \
         (list (isa? h :dog :animal) (isa? h :dog :creature) \
               (isa? 5 Int) (isa? \"x\" Int))",
    );
    assert_eq!(value, "(true true true false)");
}

#[test]
fn multimethod_dispatch_order() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(def h (make-hierarchy)) \
         (derive h :dog :animal) \
         (defmulti speak (fn [x] x) h) \
         (defmethod speak :animal [x] :animal) \
         (defmethod speak :default [x] :other) \
         (list (speak :dog) (speak :fish))",
    );
    assert_eq!(value, "(:animal :other)");
}

#[test]
fn redefine_invalidates_the_cache() {
    let mut vm = Vm::new();
    // The first call populates the cache; redefining must invalidate it.
    let value = eval_repr(
        &mut vm,
        "(defmulti f (fn [x] x)) \
         (defmethod f :a [x] :first) \
         (def first (f :a)) \
         (defmethod f :a [x] :second) \
         (list first (f :a))",
    );
    assert_eq!(value, "(:first :second)");
}

#[test]
fn missing_method_raises_invoke() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(defmulti only (fn [x] x)) \
         (defmethod only :a [x] x) \
         (try (only :b) (catch e (ex-kind e)))",
    );
    assert_eq!(value, "invoke");
}

#[test]
fn schema_reports_field_and_reason() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(try (validate [:map [:name String] [:age Int]] {:name \"ada\" :age \"old\"}) \
              (catch e (list (ex-kind e) (ex-message e))))",
    );
    assert_eq!(value, "(schema \"at age: expected Int, got String\")");
}

#[test]
fn schema_coercion_rules() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(list (coerce Int \"42\") \
               (coerce [:vector Int] [\"1\" \"2\"]) \
               (coerce [:map [:age Int]] {:age \"7\"}) \
               (valid? [:or Int String] \"x\") \
               (valid? [:enum :a :b] :c))",
    );
    assert_eq!(value, "(42 [1 2] {:age 7} true false)");
}

#[test]
fn ordered_map_preserves_insertion_order() {
    let mut vm = Vm::new();
    let value = eval_repr(
        &mut vm,
        "(def om (ordered-map :z 1 :a 2 :m 3)) \
         (put! om :z 9) \
         (list (keys om) (vals om) (get om :z) (len om))",
    );
    assert_eq!(value, "((:z :a :m) (9 2 3) 9 3)");
}
