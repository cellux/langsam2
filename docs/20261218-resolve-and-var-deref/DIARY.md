# Implementation Diary

## Purpose

This document is an append-only log of completed implementation work. Every
entry includes a timestamp. Pending work is tracked in a single `HANDOFF`
section at the end so that implementation can resume cleanly after a context
flush; earlier entries are never edited.

---

## 2026-12-18T18:19Z — Phase 1: rename `resolve-symbol` to `resolve`

- Renamed the registration and the Rust native to `resolve`/`native_resolve`,
  and updated its two error messages. `qualify-symbol` is unchanged.

## 2026-12-18T18:19Z — Phase 2: `deref` reads Vars

- Added a `Var` arm to `Vm::deref_value` returning the root value, and updated
  the method's doc comment.

## 2026-12-18T18:19Z — Phase 3: Langsam core tests

- Updated the `tests/core_test.l` assertions to `resolve` and added
  deref-on-Var coverage (`(deref (resolve 'factorial))`, calling a deref'd core
  native, special forms resolving to `nil`, macros resolving, and the old
  `resolve-symbol` name resolving to `nil`).
- Updated the `src/vm.rs` unit tests and added deref checks for a user Var and a
  Var holding `nil`.

## 2026-12-18T18:19Z — Phase 4: documentation and verification

- `CORE.md`: the `resolve` entry and the `deref` accepted-values list (now
  including Vars, with the unbound-reads-as-`nil` note).
- `cargo fmt --check`: clean.
- `cargo clippy --all-targets`: clean.
- `cargo test`: green across the lib (174 unit tests) and every integration
  suite.

## 2026-12-18T18:22Z — Arity errors

- `resolve` and `qualify-symbol` now check `args.len() != 1` and raise the
  standard `arity` error, replacing the previous `syntax` error for a missing
  argument. This also fixes extra arguments being silently ignored
  (`(resolve 'a 'b)`, `(qualify-symbol 'a 'b)`). A non-symbol still raises
  `type`.
- Added the corresponding `src/vm.rs` and `tests/core_test.l` assertions, and
  recorded RV4 in `DECISIONS.md`.
- `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test` are green.

---

## HANDOFF

No pending work. The milestone is complete against `PLAN.md`:

1. `resolve` replaces `resolve-symbol`; `qualify-symbol` is unchanged.
2. `deref`/`@` read a Var's root value.
3. Unbound Vars deref to `nil` (no separate unbound state).
4. Tests and living documentation are updated.
5. `resolve`/`qualify-symbol` raise `arity` for wrong arity (RV4).

Residual, intentionally deferred: there is still no way to *write* through a
resolved Var (`set!` requires a symbol target, not a Var object), and no
`var?`/`var-get`/`var-set` helpers. `resolve` + `deref` covers the read path
only.

Other natives read `args.first()` and raise `syntax` for a missing required
argument (`throw`, `assert`, `require`, `in-ns`, `refer`, `eval`), which is the
same inconsistency RV4 fixed for two of them; a later pass could align those
with `arity` too.
