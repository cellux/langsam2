# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification results in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green (see `DIARY.md`).

---

## Phase 1 — Type-specific native accessors

- Remove the `name` and `namespace` core registrations from `Vm::new`.
- Add `symbol-name`, `symbol-namespace`, `symbol-parts`, `keyword-name`,
  `keyword-namespace`, and `keyword-parts`, each accepting exactly one argument
  of its own kind.
- Return ordinary (non-interned) strings for the component accessors and an
  immutable `[namespace name]` tuple for the parts accessors.
- Report the existing `arity` error for the wrong number of arguments and a
  `type` error for a wrong or mismatched value.
- Remove the now-unused generic `symbol_name`/`keyword_name` Rust helpers.

**Verification:** `src/vm.rs` unit tests for the six natives, tuple shape and
immutability, type/arity errors, ordinary-string results, and the absence of
the old bindings.

## Phase 2 — Langsam core test suite

- Rework the namespaced-symbols section of `tests/core_test.l` to the six new
  accessors.
- Cover qualified and unqualified symbols and keywords, `nil` namespace slots,
  exact tuple shape and type, `/` and `ns//`, wrong-kind `type` errors, zero/
  multiple argument `arity` errors, alias-text preservation, ordinary strings
  versus `eq`, and the absence of `name`/`namespace`.

**Verification:** `cargo test` (the `core_test` integration suite).

## Phase 3 — Documentation

- Correct the living `CORE.md` reference: list the six accessors and fix the
  stale `Showable`/`repr str name` listing.
- Mark the replaced API superseded in the historical decision records
  (`20261130-initial-implementation/DECISIONS.md` and
  `20261218-namespaced-symbols-and-keywords/DECISIONS.md`) without rewriting
  their historical account.

**Verification:** repository-wide search shows no stale user-facing references
to `name`/`namespace` as core accessors.

## Phase 4 — Verification

- Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` (Rust
  unit/integration plus the Langsam core suite).

**Verification:** all commands clean/green (see `DIARY.md`).
