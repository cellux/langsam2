# Implementation Phases

## Purpose

This file turns the milestone specification in `PLAN.md` into an ordered set of
independently testable implementation phases. Each phase defines its scope,
dependencies, acceptance criteria, and verification steps without changing the
completed definition of earlier phases.

## How to use this file

- **One phase is active at a time.** Its `Status` is `in progress`; earlier
  phases are `done`, later phases are `todo`.
- **A phase is complete only when** (a) all acceptance criteria pass, (b) the
  verification commands below pass, (c) `DIARY.md` has a timestamped entry for
  the work, and (d) any decision made during the phase is recorded in
  `DECISIONS.md`.
- **Never silently redefine a completed phase.** If a phase must change, mark it
  `superseded` and link the phase that replaces it.
- **Status values:** `todo`, `in progress`, `done`, `superseded`.

## Phase index

| Phase | Title | Depends on | Status |
|---|---|---|---|
| H1 | Tuple/Struct split and literal syntax | — | done |
| H2 | `Hashable` protocol and public `hash` | H1 | done |
| H3 | Protocol-aware map/struct keys and equality | H2 | done |
| H4 | Migration, tests, and documentation | H1–H3 | done |

The phases refine `docs/20261201-dynamic-hash-map/` (hybrid maps) and the P8/P10
collection and protocol work in `docs/20261130-initial-implementation/`.

---

## H1 — Tuple/Struct split and literal syntax

**Goal:** Split immutable `Tuple`/`Struct` from mutable `Vector`/`Map` and make
`[...]`/`{...}` the immutable literals and `@[...]`/`@{...}` the mutable ones.

**Scope**
- `Object::Tuple(Vec<Value>)` and `Object::Struct(Map)`; heap `kind`/`trace` and
  GC coverage.
- Built-in type descriptors `Tuple` and `Struct`, plus `tuple?`/`struct?`.
- Reader: `[]`→Tuple, `{}`→Struct, `@[]`→Vector, `@{}`→Map; ordinary `@expr`
  dereference unchanged.
- Bytecode/compiler: `NewTuple`/`NewStruct` opcodes; literal, pattern, and
  quasiquote handling preserve collection kind.
- VM: `type_name`, `repr`, `len`, `get`, `contains?`, invocation, iteration,
  slicing, `sequence_*`, `copy`/`deepcopy`, `associative?`, `key-present?`,
  `apply`, constructors, records.
- Immutable mutation paths (`put!`, `del!`, vector element writes, `set-ref!`,
  `gep`) raise an `immutable` error for Tuple/Struct.
- Migrate the embedded core library, modules, and existing tests/scripts that
  mutate literal collections to `@[]`/`@{}`.

**Depends on:** —.

**Deliverables:** the runtime split, reader/compiler support, and migrated
sources.

**Acceptance criteria**
1. `[1 2]` reads/evaluates as an immutable `Tuple`; `@[1 2]` as a mutable
   `Vector`. `{:a 1}` as a `Struct`; `@{:a 1}` as a `Map`.
2. `repr` round-trips all four kinds; Tuple/Vector and Struct/Map are distinct
   under `=` and `type`.
3. Tuple supports indexing, `len`, iteration, invocation, and slicing (new
   Tuple); mutation raises `immutable`.
4. Struct supports `get`, `contains?`, iteration, invocation, `len`, and
   order-independent equality; mutation raises `immutable`.
5. `copy`/`deepcopy` preserve collection kind; explicit constructors convert.
6. `cargo test` passes.

**Verification:** `cargo test`.

---

## H2 — `Hashable` protocol and public `hash`

**Goal:** Make hashing a public, user-extensible protocol and route map/struct
keys through it.

**Scope**
- Register `("Hashable", ["hash"])`; add native `hash` returning `UInt`.
- Fixed VM fast paths for scalars, strings, symbols, keywords, lists, Tuple,
  Struct, and opaque identity values; user-defined dispatch via `extend-type`.
- Missing implementation or non-`UInt` result raises a `hash` exception.
- Per-operation hash context (`hash_seen`/`hash_depth`) detecting cycles,
  including re-entry through user implementations; cleanup on every path.
- Built-in types stay closed to override, matching existing protocol policy.

**Depends on:** H1.

**Acceptance criteria**
1. `(hash value)` is public and returns a `UInt`.
2. User `deftype` values dispatch to their `Hashable`/`hash` implementation;
   missing implementations raise kind `hash`.
3. Struct hashing is order-independent; tuple/list hashing is ordered.
4. Cycles and non-Hashable nested values raise `hash`.
5. `cargo test` passes.

**Verification:** `cargo test`.

---

## H3 — Protocol-aware map/struct keys and equality

**Goal:** Make key admissibility and map equality protocol-based.

**Scope**
- Refactor map/struct lookup, insertion, deletion, promotion, and equality to
  release Rust borrows before dispatching user code.
- Insertion hashes every key at every size; hash errors propagate.
- Lookup compares the stored key as the left operand via the protocol-aware
  equality path.
- `get`/`contains?`/`del!` treat a missing `Hashable` implementation or `hash`
  failure for the requested key as absent; unrelated errors propagate.
- Struct construction uses the same validation/duplicate-key rules; hash
  failures surface at construction.
- Redefining `Hashable`/`Equatable` leaves existing indexes untouched.

**Depends on:** H2.

**Acceptance criteria**
1. Map/struct insertion rejects non-Hashable keys at all sizes.
2. Forced collisions resolve through protocol-aware `=`.
3. Lookup suppresses `hash` failures but propagates unrelated errors.
4. Struct equality is order-independent and uses protocol-aware key equality.
5. Redefining a `Hashable` implementation does not rebuild existing maps.
6. `cargo test` passes.

**Verification:** `cargo test`.

---

## H4 — Migration, tests, and documentation

**Goal:** Finish the breaking-change migration and document the new defaults.

**Scope**
- Update `src/core.l`, embedded modules, golden scripts, Rust tests, and
  `BYTECODE.md`/`CORE.md` for the new literals.
- Add focused Rust and Langsam tests for the verification plan in `PLAN.md` §5.
- Record decisions in `DECISIONS.md` and work in `DIARY.md`.

**Depends on:** H1–H3.

**Acceptance criteria**
1. Every verification item in `PLAN.md` §5 has a test.
2. `cargo test` passes.
3. `cargo fmt --check` and `cargo clippy` are clean (or only pre-existing
   warnings remain).

**Verification:** `cargo test`, `cargo fmt --check`, `cargo clippy`.

---

## HANDOFF

Start with H1. The current warm state: hybrid `Map` in `src/map.rs`, structural
`hash_key`/`validate_key` in `src/vm.rs`, protocol machinery in
`src/protocols.rs`, and literal handling in `src/reader.rs`/`src/compiler.rs`.
