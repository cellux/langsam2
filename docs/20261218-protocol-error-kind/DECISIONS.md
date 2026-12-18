# Design Decisions

## Purpose

This document records the design decisions that shape the implementation of
this milestone. Decisions remain in force across phases; when a decision
changes, the original is retained and explicitly marked as superseded by a new
decision rather than deleted.

---

## PE1. `proto` becomes `protocol`

**Status:** accepted

The arithmetic/comparison dispatch-failure kind is renamed from `proto` to
`protocol`. `protocol` is the name the P9 decisions and `src/protocols.rs`
already use, and it is semantically accurate: the operation failed because no
`Arithmetic`/`Comparable` implementation was found, which a user `extend-type`
could supply. `proto` was a P4-era abbreviation of the same concept and is not
in the canonical kind list. The two kinds are unified.

No compatibility alias is kept. This intentionally breaks `ex-kind` matches on
`'proto`; Langsam has no users.

## PE2. Fallback message names the protocol method

**Status:** accepted

The `binary` fallback message previously printed the uppercased opcode
(`ADD`). It now prints the lowercase protocol method name (`add`) via
`arithmetic_method`, matching the protocol method vocabulary and the numeric
kind names (`div`/`mod`).

## PE3. Documentation policy

**Status:** accepted

Living references are corrected in place: `CORE.md` and `BYTECODE.md` now name
`protocol`. The historical P4 decision (D4 #4 in
`docs/20261130-initial-implementation/DECISIONS.md`) keeps its original `proto`
text and gains an in-place superseded note pointing at this milestone. The
append-only diary is left untouched.
