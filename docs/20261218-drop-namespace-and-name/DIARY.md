# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T16:54Z — Phase 1: type-specific native accessors

- Removed the `name` and `namespace` registrations from `Vm::new` and replaced
  the two Rust natives with six: `symbol-name`, `symbol-namespace`,
  `symbol-parts`, `keyword-name`, `keyword-namespace`, and `keyword-parts`.
- Added shared `symbol_components`/`keyword_components` argument helpers and an
  `alloc_parts_tuple` builder. Parts results are immutable tuples with an
  ordinary-string-or-`nil` namespace slot and an ordinary-string name slot.
- Removed the now-unused generic `Vm::symbol_name`/`keyword_name` helpers and
  updated the `unqualified_*` doc comments.
- Updated the `src/vm.rs` unit tests: component accessors, tuple shape and
  immutability, wrong-kind/`type` errors, wrong-arity/`arity` errors,
  ordinary-string results, and absence of the old bindings via
  `resolve-symbol`.

## 2026-12-18T16:54Z — Phase 2: Langsam core test suite

- Reworked the namespaced-symbols section of `tests/core_test.l` to the six
  accessors, including qualified/unqualified symbols and keywords, `nil`
  namespace slots, exact `[namespace name]` tuple shape, `/` and `ns//`,
  wrong-kind `type` errors, zero/multiple argument `arity` errors, ordinary
  strings versus `eq`, alias-text preservation, and the absence of `name`/
  `namespace`.
- Updated the symbol/keyword and alias sections that used the old accessors.

## 2026-12-18T16:54Z — Phase 3: documentation

- `docs/20261130-initial-implementation/CORE.md` (living reference): documented
  the six accessors and corrected the stale `Showable`/`repr str name` listing
  to `repr str`.
- Marked the replaced API superseded in place in
  `docs/20261130-initial-implementation/DECISIONS.md` (the runtime native list,
  the `Showable` protocol table, and the P9 `Showable` overrides point) and in
  `docs/20261218-namespaced-symbols-and-keywords/DECISIONS.md` (NS5).
- Recorded `PHASES.md` and these decisions; historical diary/phase/plan records
  were left untouched.

## 2026-12-18T16:54Z — Phase 4: verification

- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (173 unit tests) and every integration
  suite (core_test, reader, macros, modules, p14, protocols, types, hashable,
  tuple_struct, cli, and the rest).

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. The six unary accessors are registered; `name` and `namespace` are gone.
2. Type-specific `type` errors and `arity` errors are covered by tests.
3. Component accessors return ordinary strings; parts accessors return
   immutable `[namespace name]` tuples.
4. `tests/core_test.l` and the Rust unit tests cover the new surface and the
   absence of the old bindings.
5. Living docs are corrected and historical decision records are marked
   superseded in place.

Residual, intentionally unchanged: the interned component pool stays private
and permanently resident, and `repr`/`str`/diagnostics still reconstruct a
qualified spelling from the structured components.
