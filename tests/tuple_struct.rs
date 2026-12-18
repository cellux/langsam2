//! Tuple/Struct split tests (milestone H1).
//!
//! `[...]`/`{...}` are immutable `Tuple`/`Struct`; `@[...]`/`@{...}` are
//! mutable `Vector`/`Map`. These tests pin the observable split: type
//! identity, equality, indexing, iteration, invocation, slicing, immutability,
//! reader syntax, copy/deepcopy, and `repr` round-tripping.

use langsam::{Value, Vm};

fn eval(source: &str) -> langsam::Result<Value> {
    let mut vm = Vm::new();
    vm.eval_str(source)
}

fn repr(source: &str) -> String {
    let mut vm = Vm::new();
    let value = vm
        .eval_str(source)
        .unwrap_or_else(|err| panic!("failed to evaluate {source:?}: {err}"));
    vm.repr(value)
}

fn kind(source: &str) -> String {
    eval(source)
        .map(|value| format!("{value:?}"))
        .unwrap_or_else(|err| err.kind().to_string())
}

#[test]
fn literals_produce_the_expected_kinds() {
    assert_eq!(repr("[1 2 3]"), "[1 2 3]");
    assert_eq!(repr("@[1 2 3]"), "@[1 2 3]");
    assert_eq!(repr("{:a 1}"), "{:a 1}");
    assert_eq!(repr("@{:a 1}"), "@{:a 1}");
}

#[test]
fn tuple_and_vector_are_distinct_types() {
    assert_eq!(repr("(type [1 2])"), "#<Type Tuple>");
    assert_eq!(repr("(type @[1 2])"), "#<Type Vector>");
    assert_eq!(repr("(tuple? [1 2])"), "true");
    assert_eq!(repr("(vector? [1 2])"), "false");
    assert_eq!(repr("(vector? @[1 2])"), "true");
    assert_eq!(repr("(= [1 2] @[1 2])"), "false");
}

#[test]
fn struct_and_map_are_distinct_types() {
    assert_eq!(repr("(type {:a 1})"), "#<Type Struct>");
    assert_eq!(repr("(type @{:a 1})"), "#<Type Map>");
    assert_eq!(repr("(struct? {:a 1})"), "true");
    assert_eq!(repr("(map? {:a 1})"), "false");
    assert_eq!(repr("(map? @{:a 1})"), "true");
    assert_eq!(repr("(= {:a 1} @{:a 1})"), "false");
}

#[test]
fn tuples_support_sequence_operations() {
    assert_eq!(repr("(get [10 20 30] 1)"), "20");
    assert_eq!(repr("(get [10 20 30] -1)"), "30");
    assert_eq!(repr("(len [1 2 3])"), "3");
    assert_eq!(repr("([10 20] 1)"), "20");
    assert_eq!(repr("(slice [1 2 3 4] 1 3)"), "[2 3]");
    assert_eq!(repr("(let [it (iter [10 20])] (do (next it) @it))"), "20");
    assert_eq!(repr("(= [1 2 3] [1 2 3])"), "true");
}

#[test]
fn tuples_are_immutable() {
    assert_eq!(kind("(put! [1 2] 0 9)"), "put");
    assert_eq!(kind("(del! [1 2] 0)"), "del");
    assert_eq!(kind("(gep [1 2] 0)"), "gep");
    assert_eq!(kind("(set-ref! (slice [1 2] 0 1) 0)"), "set-ref");
}

#[test]
fn structs_support_map_operations() {
    assert_eq!(repr("(get {:a 1} :a)"), "1");
    assert_eq!(repr("(get {:a 1} :b)"), "nil");
    assert_eq!(repr("(contains? {:a 1} :a)"), "true");
    assert_eq!(repr("(contains? {:a 1} :b)"), "false");
    assert_eq!(repr("(len {:a 1 :b 2})"), "2");
    assert_eq!(repr("({:a 1} :a)"), "1");
    assert_eq!(repr("(:a {:a 1})"), "1");
}

#[test]
fn structs_are_immutable_and_order_independent() {
    assert_eq!(kind("(put! {:a 1} :b 2)"), "put");
    assert_eq!(kind("(del! {:a 1} :a)"), "del");
    assert_eq!(repr("(= {:a 1 :b 2} {:b 2 :a 1})"), "true");
    assert_eq!(repr("(keys {:a 1 :b 2})"), "(:a :b)");
}

#[test]
fn struct_duplicate_keys_keep_first_position_and_last_value() {
    assert_eq!(repr("{:a 1 :b 2 :a 3}"), "{:a 3 :b 2}");
    assert_eq!(repr("(len {:a 1 :b 2 :a 3})"), "2");
}

#[test]
fn maps_and_vectors_stay_mutable() {
    assert_eq!(repr("(let [v @[1 2 3]] (do (put! v 0 9) v))"), "@[9 2 3]");
    assert_eq!(
        repr("(let [m @{:a 1}] (do (put! m :b 2) m))"),
        "@{:a 1 :b 2}"
    );
    assert_eq!(repr("(let [m @{:a 1 :b 2}] (do (del! m :a) m))"), "@{:b 2}");
}

#[test]
fn at_reader_form_still_derefs_other_expressions() {
    assert_eq!(repr("(let [m @{:a 1}] @(gep m :a))"), "1");
    assert_eq!(repr("(let [x 5 m @{:a x} r (gep m :a)] @r)"), "5");
}

#[test]
fn quote_and_quasiquote_preserve_kind() {
    assert_eq!(repr("'[1 2]"), "[1 2]");
    assert_eq!(repr("'@[1 2]"), "@[1 2]");
    assert_eq!(repr("'[:a 1]"), "[:a 1]");
    assert_eq!(repr("'@{:a 1}"), "@{:a 1}");
    assert_eq!(repr("`[1 ,(+ 1 1) 3]"), "[1 2 3]");
    assert_eq!(repr("`@[1 ,(+ 1 1) 3]"), "@[1 2 3]");
    assert_eq!(repr("`{:a ,(+ 0 1)}"), "{:a 1}");
    assert_eq!(repr("`@{:a ,(+ 0 1)}"), "@{:a 1}");
}

#[test]
fn repr_round_trips_through_read_string() {
    assert_eq!(
        repr("(read-string (repr [1 {:a \"s\"}]))"),
        "[1 {:a \"s\"}]"
    );
    assert_eq!(
        repr("(read-string (repr @[1 {:a \"s\"}]))"),
        "@[1 {:a \"s\"}]"
    );
    assert_eq!(repr("(read-string (repr @{:a [1 2]}))"), "@{:a [1 2]}");
}

#[test]
fn copy_preserves_kind_and_constructors_convert() {
    assert_eq!(repr("(copy [1 2])"), "[1 2]");
    assert_eq!(repr("(copy @[1 2])"), "@[1 2]");
    assert_eq!(repr("(copy {:a 1})"), "{:a 1}");
    assert_eq!(repr("(copy @{:a 1})"), "@{:a 1}");
    assert_eq!(repr("(deepcopy {:a [1 2]})"), "{:a [1 2]}");
    assert_eq!(repr("(Tuple @[1 2])"), "[1 2]");
    assert_eq!(repr("(Vector [1 2])"), "@[1 2]");
    assert_eq!(repr("(Struct @{:a 1})"), "{:a 1}");
    assert_eq!(repr("(Map {:a 1})"), "@{:a 1}");
}

#[test]
fn immutable_collections_can_be_keys() {
    assert_eq!(repr("(get {[1 2] :ok} [1 2])"), ":ok");
    assert_eq!(repr("(get {{:a 1} :ok} {:a 1})"), ":ok");
    assert_eq!(kind("{@[1] :bad}"), "hash");
    assert_eq!(kind("{@{:a 1} :bad}"), "hash");
}

#[test]
fn vector_and_tuple_constructors() {
    assert_eq!(
        repr("(= @[1 2 3] (vector 1 2 3) (Vector '(1 2 3)))"),
        "true"
    );
    assert_eq!(repr("(= [1 2 3] (tuple 1 2 3) (Tuple @[1 2 3]))"), "true");
}

#[test]
fn map_and_struct_iteration_yield_tuples() {
    assert_eq!(
        repr("(map (fn [pair] pair) {:a 1 :b 2})"),
        "([:a 1] [:b 2])"
    );
    assert_eq!(
        repr("(map (fn [pair] pair) @{:a 1 :b 2})"),
        "([:a 1] [:b 2])"
    );
    assert_eq!(repr("(let [it (iter @{:a 1 :b 2})] (tuple? @it))"), "true");
    assert_eq!(
        repr("(let [it (iter @{:a 1 :b 2})] (vector? @it))"),
        "false"
    );
}
