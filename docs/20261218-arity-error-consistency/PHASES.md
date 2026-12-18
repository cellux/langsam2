# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green.

---

## Phase 1 — Arity helpers

- Add `arity_error_min` and `arity_error_range` next to `arity_error`, exposed
  to the rest of the crate.

**Verification:** existing suites compile and stay green.

## Phase 2 — Native functions and macros

- Replace the arg-count guards in the listed natives (macros and functions)
  with the `arity` helpers, and validate fixed arities exactly (rejecting extra
  arguments).

**Verification:** `wrong_arity_raises_arity` unit test.

## Phase 3 — Protocol and type natives

- `defprotocol` (min 1), `extend-type` (min 3), `deftype` (2..=3).

**Verification:** the same unit test covers these through `eval`.

## Phase 4 — Built-in callables

- Keyword/map/struct/vector/tuple/slice invocation require exactly one
  argument; `Type` invocation requires exactly one; protocol method values
  require at least the receiver.

**Verification:** `wrong_arity_raises_arity` plus `tests/core_test.l`.

## Phase 5 — Tests and documentation

- Extend `wrong_arity_raises_arity` with every affected form.
- Add the catchable cases to `tests/core_test.l`.
- Record the milestone; `cargo fmt --check`, `cargo clippy --all-targets`,
  `cargo test`.

**Verification:** all commands clean/green.
