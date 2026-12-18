# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green (see `DIARY.md`).

---

## Phase 1 — Rename `resolve-symbol` to `resolve`

- Rename the registration, the `native_resolve` function, and its two error
  messages.
- Leave `qualify-symbol` as-is.

**Verification:** `src/vm.rs` unit tests.

## Phase 2 — `deref` reads Vars

- Add a `Var` arm to `Vm::deref_value` returning the root value.
- Update the method's doc comment.

**Verification:** unit tests dereferencing a core Var, a user Var, and a Var
holding `nil`.

## Phase 3 — Langsam core tests

- Update the `resolve-symbol` assertions in `tests/core_test.l` to `resolve`.
- Add deref-on-Var assertions and a check that the old name no longer resolves.

**Verification:** `cargo test --test core_test`.

## Phase 4 — Documentation and verification

- Update the living `CORE.md` `resolve` entry and the `deref` accepted-values
  list.
- Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`.

**Verification:** all commands clean/green.
