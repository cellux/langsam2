# Implementation Phases

## Purpose

This file turns the milestone specification in `PLAN.md` into an ordered set of
independently testable implementation phases. Each phase will define its scope,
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
| H1 | Hybrid map representation and storage | — | done |
| H2 | VM hashing, key validation, map operations | H1 | done |
| H3 | Integration with the value/VM surface | H1, H2 | done |
| H4 | Tests and documentation | H1–H3 | done |

The phases refine `docs/20261130-initial-implementation/` P8 (collections),
which shipped maps as a plain `Vec<(Value, Value)>` with linear lookup.

---

## H1 — Hybrid map representation and storage

**Goal:** Introduce the `Map`/`PromotedMap` types and make the heap, GC,
allocator, and `repr`/iteration aware of them.

**Scope**
- New `src/map.rs`: the `Map` enum, `PromotedMap`, `INLINE_LIMIT = 32`,
  ordered-iteration helpers, and the tombstone count.
- `Object::Map(Map)` replaces `Object::Map(Vec<(Value, Value)>)`.
- Heap `kind`/`trace` visit live entries in order.
- `Vm::alloc_map` is the raw constructor: it preserves order and promotes maps
  above the inline limit, without validating keys.
- `repr`, iteration, `len`, and `map_entries` consume live entries only.

**Depends on:** —.

**Deliverables:** `src/map.rs`, heap/vm updates, `map.rs` unit tests.

**Acceptance criteria**
1. A map with at most 32 entries is `Small`; a larger raw map is `Promoted`
   with a populated index.
2. `Map::len`/`live_entries`/`value_at` skip tombstones and preserve order.
3. GC traces keys and values of promoted maps.
4. Existing tests still pass.

**Verification:** `cargo test`.

---

## H2 — VM hashing, key validation, map operations

**Goal:** Implement VM-aware hashing, recursive key validation, and the
lookup/insert/delete operations for both variants.

**Scope**
- Deterministic FNV-1a `hash_key`, canonicalising floats and hashing lists
  recursively, with identity fallback and cycle breaking (`DH4`).
- `validate_key`/`key_is_stable`, recursively rejecting mutable values nested
  in lists (`DH5`).
- `map_insert` (promote on the 33rd distinct key), `map_delete` (tombstone
  promoted maps), `map_lookup`, `find_in_promoted`.
- Insertion rejects invalid keys with `key`; lookup/`del!`/`gep` treat them as
  absent.

**Depends on:** H1.

**Deliverables:** VM map operations and their unit tests.

**Acceptance criteria**
1. Promotion happens on the 33rd distinct key and not on updates (`DH2`).
2. Deleting then reinserting appends; updates keep position (`DH3`).
3. Forced hash collisions resolve via equality.
4. Mutable values nested in list keys are rejected; invalid lookups are absent.

**Verification:** `cargo test`.

---

## H3 — Integration with the value/VM surface

**Goal:** Route every map path through the new representation without changing
observable semantics.

**Scope**
- `NewMap` builds via the validating insertion path, so literals and `put!`
  agree on promotion, duplicate keys, and errors (`DH5`).
- `get`, keyword/map invocation, `contains?`, `put!`, `del!`, `gep`, `len`,
  `keys`/`vals`, iteration, and `repr` behave identically before and after
  promotion.
- Map equality is order-independent and hash-assisted when available (`DH7`).
- `copy`/`deepcopy` rebuild from live entries (`DH6`).

**Depends on:** H1, H2.

**Acceptance criteria**
1. All prior map tests pass unchanged.
2. Small and promoted maps produce the same errors and results.
3. Order-independent equality holds across different insertion orders.

**Verification:** `cargo test` (including `tests/core_test.l`).

---

## H4 — Tests and documentation

**Goal:** Lock the behaviour in with focused tests and record the design.

**Scope**
- Unit tests for sizes 31/32/33, promotion, update/delete/reinsert, ordering,
  collisions, key categories, recursive validation, invalid lookups, float
  canonicalisation, copies, and GC.
- A focused section in `tests/core_test.l` demonstrating ordering, promotion,
  mutation, and key semantics.
- Documentation of the hybrid representation and threshold (`DECISIONS.md`,
  this file, `DIARY.md`, and the `src/map.rs` module docs).

**Depends on:** H1–H3.

**Acceptance criteria**
1. The new tests cover every `PLAN.md` testing item.
2. `cargo test` passes, `cargo fmt --check` is clean, and
   `cargo clippy --all-targets` is clean.

**Verification:** `cargo test`; `cargo fmt --check`; `cargo clippy --all-targets`.
