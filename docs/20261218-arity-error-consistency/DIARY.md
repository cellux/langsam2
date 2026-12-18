# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T18:29Z — Phases 1–4: arity consistency

- Added `arity_error_min` and `arity_error_range` (both `pub(crate)`) next to
  `arity_error`.
- `src/vm.rs`: switched the arg-count guards to `arity` for `macroexpand-1`,
  `macroexpand`, `with-gensyms`, `def-`, `defn`/`defn-`, `apply`, `slice`,
  `throw`, `raise`, `assert` (1..=2), `require`, `in-ns`, `refer`, `eval`
  (1..=2), `format`, `read-string`, `swap!`, `inc!`, `dec!`, `when-let`,
  `while-let`, `when-match`, `while-match`, `cond-let`, `cond-match`;
  fixed-arity forms now reject extra arguments.
- `src/protocols.rs`: `defprotocol` (min 1) and `extend-type` (min 3).
- `src/types.rs`: `deftype` (2..=3).
- Built-in callables: keyword/map/struct/vector/tuple/slice invocation and
  `Type` invocation now require exactly one argument, and protocol method
  values require at least the receiver.

## 2026-12-18T18:29Z — Phase 5: tests and verification

- Added `src/vm.rs` unit test `wrong_arity_raises_arity`, enumerating every
  affected form and asserting kind `arity` (including compile-time macro
  arity errors and the built-in callables).
- Extended `tests/core_test.l` with the catchable runtime cases and the
  built-in callables.
- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (175 unit tests) and every integration
  suite.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. Every native and built-in callable reports `arity` for a wrong argument
   count.
2. Extra arguments are no longer ignored by fixed-arity forms.
3. `arity_error_min`/`arity_error_range` centralise the range messages.
4. Tests cover the runtime and compile-time (macro) cases.

Residual, intentionally out of scope (AE4): special forms still raise `syntax`
for malformed forms, `ex-kind`/`ex-message` remain total, and `gc` ignores its
arguments.
