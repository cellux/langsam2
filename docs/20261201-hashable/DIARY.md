# Implementation Diary

## Purpose

This file is an append-only, timestamped log of completed implementation work. Earlier entries must not be edited. Pending work is tracked only in the `HANDOFF` section at the end, which the implementing agent will update before every context flush.

## HANDOFF

Milestone complete: H1–H4 are done. No pending work remains. The entries
below record the completed phases in order. See `PLAN.md` for the accepted
specification and `DECISIONS.md` for the design decisions that were resolved
during implementation.

## 2026-12-01T09:26Z — H1: Tuple/Struct split and literal syntax (done)

Completed the immutable/mutable collection split and literal syntax change.

- `Object::Tuple(Vec<Value>)` and `Object::Struct(Map)` added to `src/heap.rs`
  with GC tracing; `Tuple`/`Struct` built-in descriptors registered in
  `src/types.rs`, plus `tuple?`/`struct?` in `src/core.l`.
- Reader (`src/reader.rs`): `[...]`→Tuple, `{...}`→Struct, `@[...]`→Vector,
  `@{...}`→Map; `@expr` still reads as `(deref expr)`.
- Bytecode/compiler: `NewTuple`, `NewStruct`, `ToTuple` opcodes appended (no
  renumbering of existing opcodes); literal, pattern, and quasiquote paths
  preserve collection kind.
- VM: indexing, `len`, `get`/`contains?`, invocation, iteration, slicing,
  `sequence_*`, `copy`/`deepcopy`, `repr`, `associative?`, `key-present?`,
  `apply`, and constructors handle Tuple/Struct. Mutation paths (`put!`, `del!`,
  `gep`) raise `immutable`. Records construct from Struct inputs.
- `repr` now prefixes mutable collections: `@[1 2]` (Vector), `[1 2]` (Tuple),
  `@{:a 1}` (Map), `{:a 1}` (Struct).
- Migrated `src/core.l`, `src/modules/multimethod.l`, `src/modules/schema.l`,
  `tests/core_test.l`, golden scripts, and Rust tests to `@[]`/`@{}` at mutable
  sites; schema `:vector`/`:map` now accept Tuple/Struct and coerce to new
  collections.
- Added `tests/tuple_struct.rs` (14 tests).

Verification: `cargo test` passes (all binaries).

Next: H2 — `Hashable` protocol and public `hash`.

## 2026-12-01T09:40Z — H2: `Hashable` protocol and public `hash` (done)

- Registered `("Hashable", ["hash"])` in `src/protocols.rs`; installed native
  `hash`.
- Added `Vm::hash_value` with `hash_seen`/`hash_depth` context fields: fixed
  fast paths for scalars, strings, symbols/keywords, lists, tuples, structs, and
  opaque identity values; user types dispatch through `extend-type`.
- Missing implementations, non-`UInt` results, and cycles (including re-entry
  through a user implementation) raise kind `hash`; `StringSlice`/`Iterator`
  keep identity hashes so previously-accepted key categories still work.
- Added `tests/hashable.rs` H2 cases.

## 2026-12-01T09:45Z — H3: protocol-aware keys and equality (done)

- Removed `validate_key`/`hash_key`; key admissibility is now “hashing
  succeeds”. `map_insert` hashes every key and propagates `hash` errors;
  `get`/`contains?`/`del!` suppress `hash` failures for the requested key and
  treat them as absent, while other errors propagate.
- Rewrote map lookup/insert/delete/promotion and structural equality to release
  heap borrows before dispatching user code; stored keys are the left operand of
  the protocol-aware equality relation. `equal`/`equal_inner` are now `&mut self`
  and dispatch user `Equatable` recursively.
- `map_from_raw` falls back to identity hashing for raw (reader-syntax/copy)
  entries so construction never panics; validated runtime maps always hash.
- Added `tests/hashable.rs` H3 cases (all-sizes rejection, suppression vs
  propagation, protocol collisions, struct keys, redefinition without rebuild).

## 2026-12-01T09:50Z — H4: migration, tests, documentation (done)

- Updated `docs/20261130-initial-implementation/CORE.md` and `BYTECODE.md` for
  the new literals, Tuple/Struct/Map types, `Hashable`, and the
  `NEWTUPLE`/`NEWSTRUCT`/`TOTUPLE` opcodes.
- Added `tests/tuple_struct.rs` (14 tests) and extended `tests/hashable.rs`
  (20 tests) to cover `PLAN.md` §5.
- `cargo test`, `cargo fmt --check`, and `cargo clippy --all-targets` are clean.

The milestone is complete.

### Follow-up (same session)

- Made equality recursively protocol-aware (`equal_element`): nested elements,
  record fields, and map/struct entries now dispatch user `Equatable` while
  preserving cycle detection.
- Struct hashing now folds the entry count alongside the order-independent
  accumulator, per `PLAN.md` §2.4.
- Added `nested_user_equatable_is_dispatched` and identity/struct-value tests;
  the suite now reports 248 passing tests.

### Post-milestone addition

- Added the `tuple` native constructor (`(tuple x...)`), mirroring `vector`, so
  `(= [1 2 3] (tuple 1 2 3) (Tuple @[1 2 3]))` holds. Documented alongside
  `list`/`vector` in `CORE.md`; added a test. Suite: 249 passing.

### Rename: `set-ref` → `set-ref!`

- Renamed the Langsam binding from `set-ref` to `set-ref!` for consistency with
  the other surface mutators (`put!`, `del!`, `swap!`, `inc!`, `dec!`).
- Updated the `set!` desugaring (`src/compiler.rs`), the native registration and
  the `swap!` macro builder (`src/vm.rs`), `tests/core_test.l`, `CORE.md`, and
  the milestone `PLAN.md`/`PHASES.md`. The Rust function remains
  `native_set_ref` (Rust identifiers cannot contain `!`).
- Earlier-milestone `DIARY.md`/`DECISIONS.md` entries are historical records and
  were left unchanged; see the superseding decision below.

### Map/struct iteration yields tuples

- `make_iterator` now produces `[key value]` **tuples** for both mutable maps
  and structs (previously maps produced mutable `[key value]` vectors). This
  makes `(map f {:a 1})` and `(map f @{:a 1})` agree, and matches the fact that
  an entry is an immutable association. Updated the one affected assertion in
  `src/vm.rs`, `CORE.md`, and added `map_and_struct_iteration_yield_tuples`.
