//! `Hashable` protocol tests (milestones H2/H3).
//!
//! `(hash value)` dispatches a user `Hashable`/`hash` implementation for
//! user-defined types and otherwise uses fixed VM fast paths. Mutable
//! `Vector`/`Map` values are not Hashable. Map/struct keys are admissible only
//! when hashing them succeeds.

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

// --- H2: the protocol and `(hash ...)` -----------------------------------

#[test]
fn hash_is_public_and_returns_uint() {
    assert_eq!(repr("(uint? (hash 5))"), "true");
    assert_eq!(repr("(= (hash 5) (hash 5))"), "true");
    assert_eq!(repr("(= (hash \"abc\") (hash \"abc\"))"), "true");
    assert_eq!(repr("(= (hash 'x) (hash 'x))"), "true");
    assert_eq!(repr("(= (hash :k) (hash :k))"), "true");
}

#[test]
fn hash_is_consistent_with_equality_for_sequences() {
    assert_eq!(repr("(= (hash (list 1 2)) (hash (list 1 2)))"), "true");
    assert_eq!(repr("(= (hash [1 2]) (hash [1 2]))"), "true");
    assert_eq!(repr("(= (hash [1 2]) (hash [2 1]))"), "false");
    assert_eq!(repr("(= (hash (list 1 2)) (hash [1 2]))"), "false");
}

#[test]
fn struct_hash_is_order_independent() {
    assert_eq!(repr("(= (hash {:a 1 :b 2}) (hash {:b 2 :a 1}))"), "true");
    assert_eq!(repr("(not= (hash {:a 1}) (hash {:a 2}))"), "true");
}

#[test]
fn numeric_hash_domains_and_canonicalization() {
    assert_eq!(repr("(= (hash 1) (hash 1.0))"), "false");
    assert_eq!(repr("(= (hash 1) (hash 1u))"), "false");
    assert_eq!(repr("(= (hash 0.0) (hash -0.0))"), "true");
    assert_eq!(
        repr("(= (hash (- 1e400 1e400)) (hash (- 1e400 1e400)))"),
        "true"
    );
}

#[test]
fn user_types_dispatch_through_hashable() {
    let source = "(do (deftype P [x]) \
                  (extend-type P Hashable (hash [self] 42u)) \
                  (hash (P {:x 1})))";
    assert_eq!(repr(source), "42u");
}

#[test]
fn missing_hashable_implementation_raises_hash() {
    assert_eq!(kind("(do (deftype P [x]) (hash (P {:x 1})))"), "hash");
}

#[test]
fn non_uint_hash_result_raises_hash() {
    let source = "(do (deftype P [x]) \
                  (extend-type P Hashable (hash [self] 42)) \
                  (hash (P {:x 1})))";
    assert_eq!(kind(source), "hash");
}

#[test]
fn non_hashable_nested_values_raise_hash() {
    assert_eq!(kind("(hash @[1 2])"), "hash");
    assert_eq!(kind("(hash @{:a 1})"), "hash");
    assert_eq!(kind("(hash [1 @[2]])"), "hash");
    assert_eq!(kind("(hash (list 1 @{:a 2}))"), "hash");
    assert_eq!(kind("(hash (buffer 1))"), "hash");
}

#[test]
fn hash_detects_cycles_through_user_implementations() {
    let source = "(do (deftype R [x]) \
                  (extend-type R Hashable (hash [self] (hash (:x self)))) \
                  (def r (R {:x nil})) \
                  (put! r :x r) \
                  (hash r))";
    assert_eq!(kind(source), "hash");
}

#[test]
fn hashable_redefinition_is_observed() {
    let source = "(do (deftype P [x]) \
                  (extend-type P Hashable (hash [self] 1u)) \
                  (def before (hash (P {:x 1}))) \
                  (extend-type P Hashable (hash [self] 2u)) \
                  (list before (hash (P {:x 1}))))";
    assert_eq!(repr(source), "(1u 2u)");
}

// --- H3: protocol-aware map/struct keys --------------------------------

#[test]
fn insertion_rejects_non_hashable_keys_at_all_sizes() {
    assert_eq!(kind("(let [m @{}] (put! m @[1] :x))"), "hash");
    let promoted = "(let [m @{}] (each (fn [i] (put! m i i)) (range 33)) \
                    (put! m @[1] :x))";
    assert_eq!(kind(promoted), "hash");
}

#[test]
fn lookup_treats_non_hashable_keys_as_absent() {
    assert_eq!(repr("(get @{:a 1} @[1])"), "nil");
    assert_eq!(repr("(contains? @{:a 1} @[1])"), "false");
    assert_eq!(repr("(del! (let [m @{:a 1}] m) @[1])"), "nil");
    let promoted = "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) \
                    (list (get m @[1 2]) (contains? m @{:a 1}) (del! m (buffer 1))))";
    assert_eq!(repr(promoted), "(nil false nil)");
}

#[test]
fn unrelated_hash_errors_propagate_from_lookup() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] (raise 'boom \"nope\"))) \
                  (try (get @{} (K {:x 1})) (catch e (ex-kind e))))";
    assert_eq!(repr(source), "boom");
}

#[test]
fn protocol_equality_resolves_map_keys() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (extend-type K Equatable (equal [self other] (= (:x self) (:x other)))) \
                  (def m @{}) \
                  (put! m (K {:x 1}) :one) \
                  (put! m (K {:x 2}) :two) \
                  (list (get m (K {:x 1})) (get m (K {:x 2})) (contains? m (K {:x 1}))))";
    assert_eq!(repr(source), "(:one :two true)");
}

#[test]
fn protocol_equality_resolves_promoted_collisions() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (extend-type K Equatable (equal [self other] (= (:x self) (:x other)))) \
                  (def m @{}) \
                  (each (fn [i] (put! m (K {:x i}) i)) (range 40)) \
                  (list (get m (K {:x 7})) (get m (K {:x 39})) (len m)))";
    assert_eq!(repr(source), "(7 39 40)");
}

#[test]
fn struct_keys_use_protocol_aware_hashing() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (extend-type K Equatable (equal [self other] (= (:x self) (:x other)))) \
                  (get {(K {:x 1}) :one} (K {:x 1})))";
    assert_eq!(repr(source), ":one");
    assert_eq!(repr("(get {[1 2] :ok} [1 2])"), ":ok");
}

#[test]
fn redefining_hash_does_not_rebuild_existing_maps() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (def m @{}) \
                  (each (fn [i] (put! m (K {:x i}) i)) (range 33)) \
                  (extend-type K Hashable (hash [self] 1u)) \
                  (get m (K {:x 0})))";
    assert_eq!(repr(source), "nil");
}

#[test]
fn struct_equality_is_protocol_aware_and_order_independent() {
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (extend-type K Equatable (equal [self other] (= (:x self) (:x other)))) \
                  (= {(K {:x 1}) :a (K {:x 2}) :b} {(K {:x 2}) :b (K {:x 1}) :a}))";
    assert_eq!(repr(source), "true");
}

#[test]
fn identity_values_hash_by_identity() {
    assert_eq!(
        repr("(let [f (fn [] 1) g (fn [] 1)] (list (= (hash f) (hash f)) (= (hash f) (hash g)) (uint? (hash (type 5)))))"),
        "(true false true)"
    );
}

#[test]
fn struct_values_need_not_be_hashable_until_hashed() {
    assert_eq!(
        repr("(let [s {:a @[1 2]}] (list (get s :a) (try (hash s) (catch e (ex-kind e)))))"),
        "(@[1 2] hash)"
    );
    assert_eq!(repr("(hash (list 1 2))"), repr("(hash (list 1 2))"));
}

#[test]
fn nested_user_equatable_is_dispatched() {
    // A user `Equatable` that ignores the field distinguishes protocol-aware
    // from structural equality inside sequences, records, and map entries.
    let source = "(do (deftype K [x]) \
                  (extend-type K Hashable (hash [self] 0u)) \
                  (extend-type K Equatable (equal [self other] true)) \
                  (list (= [(K {:x 1})] [(K {:x 2})]) \
                        (= (list (K {:x 1})) (list (K {:x 2}))) \
                        (= {(K {:x 1}) :v} {(K {:x 2}) :v})))";
    assert_eq!(repr(source), "(true true true)");
}
