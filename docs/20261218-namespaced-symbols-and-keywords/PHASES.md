# Implementation Phases

## Purpose

This document turns `PLAN.md` into an ordered sequence of independently
implementable and testable phases. Each phase should be completed as a stable
milestone and should record its verification results separately in `DIARY.md`.

All phases below are complete. Verification was `cargo fmt --check` clean and
`cargo test` green (see `DIARY.md`).

---

## Phase 1 — Structured symbol/keyword storage and component interning

- Change `Object::Symbol`/`Object::Keyword` to separate
  `namespace: Option<InternedText>` plus `name: InternedText`.
- Add the heap-owned `InternedText` component pool, with content equality and
  hashing and cheap cloning.
- Intern symbols and keywords by `(namespace, name)` rather than by a combined
  spelling. Ordinary strings stay non-interned.
- Keep interned symbols/keywords as permanent GC roots; component text needs no
  tracing.

**Verification:** `src/heap.rs` unit tests cover pair interning, cross-kind
component sharing, and non-interned strings; `src/gc.rs` still passes.

## Phase 2 — Shared qualification grammar

- Add `src/naming.rs` with `parse_qualified` and `ParseError`.
- Accept `foo`, `x.y`, `/`, `ns/foo`, and `ns//`; reject `/foo`, `foo/`, `//`,
  `a//b`, and `a/b/c`.

**Verification:** `src/naming.rs` unit tests.

## Phase 3 — VM accessors, resolution, and public natives

- Replace `symbol_name`/`keyword_name` with `symbol_parts`/`keyword_parts` and
  unqualified/qualified local-name helpers.
- Add `resolve_parts`; make `resolve_var_in`/`resolve_var` unqualified
  wrappers. Remove textual `split_once('/')` from resolution.
- Add `alloc_symbol_parts`/`alloc_keyword_parts`.
- Rework `name` (symbols/keywords only, local component), add `namespace`, and
  parse `symbol`/`keyword` constructor input with the shared grammar.
- Remove `Showable/name`.

**Verification:** `src/vm.rs` unit tests for `name`/`namespace`, interning,
constructor parsing, malformed-input `cast` errors, non-interned result
strings, and structured qualified resolution.

## Phase 4 — Reader integration

- Parse symbols and keywords into structured components via `parse_qualified`.
- Keep auto-keyword (`::`, `::alias/`) resolution, storing the resolved
  namespace.

**Verification:** reader unit tests plus the `tests/scripts/reader/qualified.l`
golden fixture.

## Phase 5 — Compiler integration

- Compile symbols with `(namespace, name)` components.
- Recognize special forms and pattern heads only for unqualified names; require
  unqualified binding/definition names.
- Resolve qualified names through aliases then full namespace names.

**Verification:** existing program/macro/exception/protocol/module suites.

## Phase 6 — Protocols, types, and diagnostics

- Update protocol/type symbol consumers to the new accessors.
- Update `str`, `repr`, and diagnostics to reconstruct from components.

**Verification:** protocol/type/hashable suites and `core_test.l`.

## Phase 7 — Tests and documentation

- Extend `tests/core_test.l` with name/namespace, construction, alias
  preservation, interning, non-interned strings, rejection, and round-trip
  coverage.
- Mark the superseded 20261130 records; record decisions and diary entries.

**Verification:** full `cargo test` and `cargo fmt --check`; all green.
