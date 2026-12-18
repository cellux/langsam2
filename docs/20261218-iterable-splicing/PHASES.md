# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase is completed as a stable
milestone and records its verification in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean,
`cargo clippy --all-targets` clean, and `cargo test` green (see `DIARY.md`).

---

## Phase 1 — Shared iterable materialisation helper

- Add `Vm::iterable_items`, returning the iteration-order elements of any
  built-in iterable (`nil`, proper lists, tuples, vectors, vector slices,
  strings/string slices, buffers, maps, structs) and `None` otherwise.
- Refactor `Vm::make_iterator` to delegate to it, keeping the specific
  "cannot iterate an improper list" diagnostic.

**Verification:** existing `iter`/iteration suites stay green.

## Phase 2 — Widen the materialising operations

- Route `OpCode::Append` (`,@`), `OpCode::ToVector`, `OpCode::ToTuple`,
  `native_reverse`, and the `Vector`/`Tuple` arms of `Vm::type_new` through
  `iterable_items`, preserving each operation's error kind and message.
- Leave `Vm::sequence_items` and its strict callers (`:refer` validation and
  the `Vector`/`Tuple` equality fast path) unchanged.

**Verification:** `src/vm.rs` unit test covering strings, buffers, slices,
maps, structs, the preserved error kinds, and the improper-list diagnostic.

## Phase 3 — Langsam core tests

- Extend the quasiquote section of `tests/core_test.l` with iterable splicing
  into lists, tuples, and vectors.
- Extend the collections section with `reverse` and `Vector`/`Tuple`
  conversions over non-sequence iterables.

**Verification:** `cargo test --test core_test`.

## Phase 4 — Documentation and verification

- Update `CORE.md`: `,@` splices any iterable; `reverse` and the `Vector`/
  `Tuple` conversions accept any iterable; point at the Iterable list.
- Run `cargo fmt --check`, `cargo clippy --all-targets`, and `cargo test`.

**Verification:** all commands clean/green.
