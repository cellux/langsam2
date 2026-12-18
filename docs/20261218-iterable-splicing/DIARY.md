# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T17:24Z — Phase 1: shared iterable materialisation helper

- Added `Vm::iterable_items`, returning the iteration-order elements of any
  built-in iterable (`nil`, proper lists, tuples, vectors, vector slices,
  strings/string slices, buffers, maps, structs) and `None` otherwise.
- Refactored `Vm::make_iterator` to delegate to it, preserving the specific
  "cannot iterate an improper list" diagnostic for improper lists.

## 2026-12-18T17:24Z — Phase 2: widen the materialising operations

- Routed `OpCode::Append` (`,@`), `OpCode::ToVector`, `OpCode::ToTuple`,
  `native_reverse`, and the `Vector`/`Tuple` arms of `Vm::type_new` through
  `iterable_items`, keeping each operation's error kind and message.
- Left `Vm::sequence_items` and its strict callers (`:refer` validation and the
  `Vector`/`Tuple` equality fast path) unchanged.
- Added the `src/vm.rs` unit test
  `splicing_and_materialisation_accept_any_iterable`.

## 2026-12-18T17:24Z — Phase 3: Langsam core tests

- Extended the quasiquote section of `tests/core_test.l` with iterable splicing
  of nil, tuples, vectors, strings, buffers, slices, maps, and structs into
  lists, tuples, and vectors.
- Extended the collections section with `reverse` and `Vector`/`Tuple`
  conversions over non-sequence iterables and their preserved error kinds.

## 2026-12-18T17:24Z — Phase 4: documentation and verification

- `CORE.md`: `,@` splices any iterable; `reverse` and the `Vector`/`Tuple`
  conversions accept any iterable; the quasiquote and collections entries point
  at the Iterable list.
- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (174 unit tests) and every integration
  suite.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. `,@`, `reverse`, and `(Vector x)`/`(Tuple x)` accept any built-in iterable.
2. Element types and order match `iter`.
3. `sequence_items` remains the strict sequence predicate for `:refer` and
   equality.
4. All error kinds and the improper-list diagnostic are preserved.
5. Tests and living documentation are updated.

Residual, intentionally deferred: user-defined `Iterable` implementations are
not yet spliced/collected through the `Iterable`/`Iterator` protocol; only
built-in iterables are covered. That can be a follow-up if user iterables become
common.
