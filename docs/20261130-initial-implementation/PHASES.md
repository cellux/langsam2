# Implementation Phases

## Purpose

This file turns the milestone specification in `PLAN.md` into an ordered set of
independently testable implementation phases. Each phase defines its own scope,
dependencies, acceptance criteria, and verification steps without changing the
completed definition of earlier phases.

## How to use this file

- **One phase is active at a time.** Its `Status` is `in progress`; earlier
  phases are `done`, later phases are `todo`.
- **A phase is complete only when** (a) all acceptance criteria pass, (b) the
  verification commands below pass, (c) `DIARY.md` has a timestamped entry for
  the work, and (d) any decision made during the phase is recorded in
  `DECISIONS.md`.
- **Never silently redefine a completed phase.** If a phase must change, mark it
  `superseded` and link the phase that replaces it.
- **Status values:** `todo`, `in progress`, `done`, `superseded`.
- The `HANDOFF` section at the end of `DIARY.md` is updated at the end of every
  session with the exact next action.

## Phase index

| Phase | Title | Depends on | Status |
|---|---|---|---|
| P1 | Library skeleton, error model, VM lifecycle, CLI shell | — | done |
| P2 | Value representation, GC, roots, diagnostics | P1 | done |
| P3 | Reader and readable data | P1, P2 | done |
| P4 | Bytecode, primitive compiler/VM, tail calls | P2, P3 | done |
| P5 | Functions, closures, Vars, namespaces, control flow | P4 | done |
| P6 | Basic pattern compilation | P5 | done |
| P7 | Macros and expansion tooling | P5 | done |
| P8 | Collections, mutation, references, copying, iteration | P5 | done |
| P9 | Protocols and dispatch caches | P8 | done |
| P10 | Type descriptors and records | P9 | done |
| P11 | Full pattern compiler and shared binding | P6, P8, P10 | done |
| P12 | Exceptions, handler unwinding, `eval` | P5, P10 | done |
| P13 | Embedded modules, `require`, REPL/script CLI | P12 | done |
| P14 | Multimethods, hierarchies, schemas, ordered maps | P10, P12 | done |
| P15 | Schnell-like end-to-end smoke test | P13, P14 | rejected |
| P16 | Literate core test (`core_test.l`) | P1–P14 | done |

Deviation from `PLAN.md` §18: proper tail calls are implemented in **P4** (with
the calling convention), not in the phase that also covers exceptions. `PLAN.md`
§9/§16 left tail calls conditional; `D1` makes them mandatory from the VM phase.

## Project conventions and assumptions

These are working assumptions to keep the phases actionable. Confirm or amend
them at the start of P1; if changed, record the change as `D11`.

- **A1 — Crate layout.** A single Cargo crate `langsam` with `src/lib.rs` (the
  reusable library) and `src/main.rs` (the CLI). No external *runtime*
  dependencies; `std` only. Test-only dependencies are permitted but should
  default to none.
- **A2 — Toolchain.** Edition 2021, stable Rust.
- **A3 — Source layout.** `src/value.rs`, `src/heap.rs`, `src/gc.rs`,
  `src/error.rs`, `src/reader.rs`, `src/bytecode.rs`, `src/compiler.rs`,
  `src/vm.rs`, `src/namespace.rs`, `src/protocols.rs`, `src/types.rs`,
  `src/builtins/`, plus `src/core/*.l` for embedded core modules.
- **A4 — Tests.** Unit tests inline; integration tests in `tests/`; Langsam
  golden scripts under `tests/scripts/`; a shared `tests/support/` harness.
- **A5 — Docs.** `BYTECODE.md` (P4) and `CORE.md` (grown from P5/P6) are added
  under this directory and kept current.

---

## P1 — Library skeleton, error model, VM lifecycle, CLI shell

**Goal:** A buildable, testable Rust crate with the public API surface stubbed
and a working CLI/REPL shell.

**Scope**
- Cargo crate `langsam` with library and binary targets.
- `error.rs`: a library-level `Error`/`Result` type, plus the internal
  `Control` enum reserved for D3 unwinding (defined, minimally used).
- `vm.rs`: `Vm` struct with `new`/configuration and lifecycle; placeholder
  `eval_str`/`eval_form` entry points returning `Result`.
- `main.rs`: argument parsing for `-e <expr>`, a script path, and interactive
  REPL mode; `--help`/`--version`.
- Test harness and CI-style `cargo test` wiring.

**Out of scope:** any real evaluation, values beyond placeholders, bytecode.

**Depends on:** —.

**Decisions:** D2 (Vm lifecycle shape), D3 (`Control` enum).

**Deliverables**
- `Cargo.toml`, `src/lib.rs`, `src/main.rs`, `src/error.rs`, `src/vm.rs`.
- `tests/cli.rs` covering argument parsing and `--help`.

**Acceptance criteria**
1. `cargo build` and `cargo test` succeed with no warnings.
2. `cargo run -- --help` prints usage listing `-e` and script execution.
3. `cargo run -- --version` prints a version.
4. `cargo run -- -e '(+ 1 2)'` exits non-zero with a clear "not implemented"
   diagnostic (no panic, no crash).
5. Starting the REPL with no arguments presents a prompt and exits cleanly on
   EOF.
6. The library exposes `Vm::new`, a configuration entry point, and an
   `eval_str`-style method returning `Result`.

**Verification:** `cargo test`; the `cargo run` commands above; `cargo clippy`
(if available) with no errors.

**Handoff note:** record the confirmed/amended A1–A5 conventions.

---

## P2 — Value representation, GC, roots, diagnostics

**Goal:** The `Copy` `Value` model, slab heap, non-moving mark-sweep GC,
explicit roots, and diagnostics, per `D2`.

**Scope**
- `value.rs`: `Value` enum (`Nil`, `Bool`, `Int`, `UInt`, `Float`, `Char`,
  `Ref(ObjId)`), immediate constructors, `eq`, and stubs for `=`/hash/repr.
- `heap.rs`: `Object` enum with all kinds named in `D2` (storage only; full
  operations come later), slab allocation and free list, interning tables for
  symbols/keywords.
- `gc.rs`: mark-sweep collector, root set (VM registers placeholder, frame
  stack, constant pools, namespace/Var tables, module cache, native root stack),
  `push_root`/`pop_root`, cycle-safe traversal.
- `error.rs`/diagnostics: `(gc)` native hook and value diagnostics.
- Debug-only `ObjId` generation tags (feature-gated).

**Out of scope:** collection operations, arithmetic semantics beyond storage,
compiler/VM.

**Depends on:** P1.

**Decisions:** D2 (all), D4 (hash consistency requirements), D3 (`Exception`
object kind).

**Deliverables**
- `src/value.rs`, `src/heap.rs`, `src/gc.rs` with unit tests.
- A GC stress test that allocates a large graph, drops roots, collects, and
  asserts reclaimed counts.
- Diagnostics API (object kind/type name, `repr` stub).

**Acceptance criteria**
1. `Value` is `Copy` and its size is asserted in a test.
2. Slab allocation/free round-trips; freed slots are reused.
3. Mark-sweep: reachable objects survive; unreachable objects are reclaimed;
   cycles are collected.
4. Roots pushed via the native root stack survive collection; popped roots do
   not.
5. `eq` is identity for heap values and value-based for immediates.
6. Symbols and keywords with the same name intern to the same `ObjId`;
   strings do not.
7. A GC stress test runs with debug generation tags enabled without stale-handle
   assertions firing.

**Verification:** `cargo test` (including the stress test, also under
`cargo test --release`).

**Handoff note:** document the exact root-registration API native code must use.

---

## P3 — Reader and readable data

**Goal:** Read Langsam source text into values, per `D5` and the readable
subset of `D2`/`D4`.

**Scope**
- `reader.rs`: lexer and parser for whitespace, `;` comments, shebang,
  delimiters, symbols (`a/b`, `a.b` sugar), keywords (`:k`, `:ns/k`, `::k`),
  numbers (D4), strings/escapes, chars (`#\...`), quote/quasiquote/unquote/
  splice sugar, `@` deref sugar, lists (incl. dotted), vectors, maps.
- `read-string` native operation returning one form.
- Readable data values: nil, bool, numbers, char, string, symbol, keyword,
  cons/list, vector, map.
- `repr` for readable data with deterministic map key order; round-trip through
  `read-string`.

**Out of scope:** macro expansion, compilation, buffers, records.

**Depends on:** P1, P2.

**Decisions:** D5 (all), D4 (literals), D2 (interning, string storage).

**Deliverables**
- `src/reader.rs` with unit tests.
- Golden reader tests under `tests/scripts/reader/` (input text + expected
  `repr`).
- `BYTECODE.md` is *not* here; `READER.md` may be added if the grammar needs
  elaboration.

**Acceptance criteria**
1. Every token class in D5 parses, including `a/b`, `a.b`, dotted lists,
   `#\newline`, `0xffu`, `1e-3`.
2. Read errors are raised with kind `read` and a descriptive message
   (unterminated string/list/vector/map, odd map literal, bad escape, bad
   separator, trailing form after `read-string`).
3. `repr` of readable data round-trips through `read-string` (property test over
   a corpus).
4. Map `repr` order is deterministic across runs.

**Verification:** `cargo test`; `cargo run -- -e '(repr (read-string "..."))'`
once `-e` can print (or a unit-level equivalent).

**Handoff note:** list any D5 ambiguities discovered and resolve them as a
superseding decision if needed.

---

## P4 — Bytecode, primitive compiler/VM, tail calls

**Goal:** Compile a primitive subset of forms to register bytecode and execute
it, including proper tail calls, per `D1`.

**Scope**
- `bytecode.rs`: instruction encoding/decoding, constant pool, function
  prototypes, disassembler.
- `compiler.rs`: lowering for literals, `if`, `do`, `quote`, `while`, function
  calls, arithmetic/comparison, local register allocation (simple, not yet
  optimizing).
- `vm.rs`: register-window stack, `CALL`/`TAILCALL`/`RETURN` with frame reuse,
  open upvalues and `CLOSURE`, `JMP`/conditional jumps, specialized arithmetic
  fast paths with `PROTO` fallback stubs.
- `BYTECODE.md`: the documented, portable format (opcode numbers, little-endian
  operands, tagged constant pool).

**Out of scope:** `def`/namespaces, closures over real lexical scopes, macros,
exceptions, protocols (fast paths only stubbed).

**Depends on:** P2, P3.

**Decisions:** D1 (all), D2 (Value), D4 (numeric ops).

**Deliverables**
- `src/bytecode.rs`, `src/compiler.rs`, `src/vm.rs` with unit tests.
- `BYTECODE.md`.
- Disassembler used by tests and a `--dump-bytecode` debug flag.

**Acceptance criteria**
1. Literals, arithmetic, comparison, `if`, `do`, and `while` compile and
   produce correct results.
2. Wrapping Int/UInt arithmetic and D4 div/mod-by-zero behavior are covered by
   tests.
3. `TAILCALL` reuses the frame: a tail-recursive loop of ≥1,000,000 iterations
   runs in constant stack.
4. Non-tail recursion of moderate depth works and unwinds correctly.
5. `PROTO` fallback is reached for non-primitive operand types (verified by a
   stub protocol hook).
6. `BYTECODE.md` matches the encoder/decoder (a round-trip test encodes,
   decodes, and compares).

**Verification:** `cargo test`; `cargo run -- --dump-bytecode -e '...'`;
`cargo run -- -e '(+ 1 2)'` prints `3`.

**Handoff note:** freeze the v1 opcode table; record any additions as a
superseding decision.

---

## P5 — Functions, closures, Vars, namespaces, control flow

**Goal:** The evaluation core: `def`, `fn`, `let`, `while`, lexical closures,
Vars, namespaces, and the `defn` macro, per `D6`/`D7`.

**Scope**
- `namespace.rs`: `Namespace` and `Var` objects, resolution order (D7),
  `def`/`in-ns`/`alias`/`refer`.
- Compiler support for `def`, `fn`, `let` (symbol bindings first), `while`,
  nested functions, and upvalue capture.
- `defn`/`defn-` as macros over `def` + `fn` (bootstrap macro machinery may be a
  minimal hand-rolled expander here; full tooling in P7).
- Special-form dispatch table; `ns` special form (creation/switch, without
  embedded loading yet).
- `CORE.md` started with the P5 subset.

**Out of scope:** pattern destructuring beyond symbols, macros beyond `defn`,
embedded modules, exceptions.

**Depends on:** P4.

**Decisions:** D6 (special forms), D7 (namespaces/resolution), D1 (Vars in
constant pool).

**Deliverables**
- `src/namespace.rs` with tests.
- Compiler/VM support for the P5 forms.
- `CORE.md` (initial).

**Acceptance criteria**
1. `def` creates/updates a Var; redefinition mutates the same Var.
2. `fn` creates closures capturing lexical locals; captured locals survive the
   defining frame's return.
3. `let` binds left-to-right with shadowing; nested `let` works.
4. `while` loops and returns the documented value.
5. Symbol resolution follows the D7 order, including a lexical local shadowing
   a Var.
6. Qualified `ns/name` resolution works across two namespaces.
7. Unbound-Var reference raises a `syntax` error (D7).
8. `defn` expands and defines a callable function.

**Verification:** `cargo test`; integration scripts under `tests/scripts/`;
`cargo run -- -e '(do (defn f [x] (* x x)) (f 9))'` prints `81`.

**Handoff note:** list which D6 core names are implemented vs. deferred.

---

## P6 — Basic pattern compilation

**Goal:** Compile symbol, literal, and simple parameter/vector patterns to
registers, per `PLAN.md` §10.

**Scope**
- Pattern representation shared by `let`, `fn` params, `def`, `if-let`,
  `if-match`, and catch clauses (catch wiring lands in P12).
- Simple symbol parameters compile to direct register moves (no environment
  map).
- Literal patterns, type-head patterns (via `isa?` stub), positional vector
  patterns, `&` rest, `&opt` with defaults and presence flags.
- `if-let` (truthiness) and `if-match` (match-failure) macros.

**Out of scope:** map/`:keys` destructuring, `and`/`or`/`pred`/`guard`,
quasiquoted patterns, catch clauses.

**Depends on:** P5.

**Decisions:** D6, D9 (to be drafted before this phase).

**Deliverables**
- Pattern compiler module with tests.
- `CORE.md` updated with `if-let`/`if-match` and parameter rules.

**Acceptance criteria**
1. Symbol parameters bind with no environment allocation (asserted by an
   allocation-count test).
2. Literal patterns match with `=` and fail otherwise.
3. Vector patterns bind positionally, support `&` and `&opt`, and fail when
   required items are missing.
4. `&opt` defaults evaluate in the binding environment and can reference earlier
   bindings; presence flags are correct.
5. `if-let` short-circuits on falsey rhs; `if-match` falls back only on `bind`
   failures.

**Verification:** `cargo test`; `tests/scripts/bind/` golden scripts.

**Handoff note:** note any pattern forms whose compilation is deferred to P11.

---

## P7 — Macros and expansion tooling

**Goal:** User-defined unhygienic macros with the expansion APIs named in D6,
per `PLAN.md` §9.

**Scope**
- `defmacro`, macro status on Vars, namespace-aware expansion in the compiler.
- `macroexpand-1`, `macroexpand`, `gensym`, `with-gensyms`, symbol
  qualification helpers (`qualify-symbol`, `resolve-symbol`).
- `quote`/`quasiquote` fully wired into expansion (already read in P3; now
  compiled/evaluated correctly in macro context).
- `CORE.md` macro tooling section.

**Out of scope:** hygiene, macro-generating-macro debugging aids beyond the
named APIs.

**Depends on:** P5.

**Decisions:** D6, D7 (symbol qualification).

**Deliverables**
- Macro expansion in the compiler; macro tooling natives.
- `tests/scripts/macro/` golden scripts.

**Acceptance criteria**
1. `defmacro` defines a compile-time binding usable in later forms.
2. Expansion happens at compile time and is recursive until a non-macro head.
3. `gensym` produces unique symbols; `with-gensyms` binds them.
4. `macroexpand-1` expands one step; `macroexpand` expands fully.
5. Macros can emit `let`/`fn`/`if` forms that compile correctly.
6. A macro that expands to itself produces a clear error rather than infinite
   recursion.

**Verification:** `cargo test`; macro golden scripts; `cargo run -- -e` with an
inline `defmacro`.

**Handoff note:** document the expansion order relative to pattern binding.

---

## P8 — Collections, mutation, references, copying, iteration

**Goal:** The full collection/generic-operation surface of `PLAN.md` §11–§12.

**Scope**
- Operations: `get`, `contains?`, `put!`, `del!`, `len`, `slice`, `copy`,
  `deepcopy`.
- Mutation: `set!`, `swap!`, `inc!`, `dec!`; explicit reference objects from
  `gep` (no mutable cons cells).
- Iteration: `iter`, `deref`, `next`; iterators for nil/list/vector/map/buffer
  and strings by codepoint.
- `Invokable/invoke` conveniences for maps, vectors, keywords, types.
- `apply`; `deepcopy` cycle rejection; `repr`/`str`/`name`/`format` completion
  for collections.
- `CORE.md` collections section.

**Out of scope:** protocol machinery (P9) — built-ins may be direct natives
here and re-expressed as protocols in P9; records (P10).

**Depends on:** P5.

**Decisions:** D2 (mutability, hashability), D6 (mutation macros), `PLAN.md`
§5/§11/§12.

**Deliverables**
- Collection natives and iterator objects.
- `tests/scripts/coll/` golden scripts.

**Acceptance criteria**
1. Vector O(1) index get/put; map get/put/del with missing-key `nil` and
   `contains?` presence distinction.
2. Map keys must be hash-stable; mutable keys are rejected.
3. `slice` shares backing storage; writes are visible both ways; negative
   indices work.
4. `copy` is shallow; `deepcopy` is deep and rejects cycles with a clear error.
5. `gep` returns a mutable reference object; `swap!` uses it; missing keys
   behave as specified.
6. Iteration yields the documented sequences for each type; exhaustion rules
   (calling `next`/`deref` past the end) raise.
7. Strings iterate codepoints; buffers iterate bytes.
8. `=` is structural for lists/vectors/buffers/maps and detects cycles.

**Verification:** `cargo test`; collection golden scripts.

**Handoff note:** list any built-ins that will move behind protocols in P9.

---

## P9 — Protocols and dispatch caches

**Goal:** User-extensible protocols with default implementations and
generation-based cache invalidation, per `PLAN.md` §7.

**Scope**
- `defprotocol`/`extend-type` (macros over core primitives), protocol objects,
  method objects, default implementations.
- Built-in protocol slots for the operations in `PLAN.md` §7 (truthiness,
  hashing, equality/comparison, arithmetic, conversion, indexing, mutation,
  length, iteration, deref, invocation, repr/str/name, slicing).
- Generic extension table for user types; optimized slots for built-ins.
- Generation counters invalidating dispatch caches on redefinition.

**Out of scope:** type descriptors/records (P10), multimethods (P14).

**Depends on:** P8.

**Decisions:** D8 (drafted before this phase), `PLAN.md` §7.

**Deliverables**
- `src/protocols.rs` with tests; `D8` recorded in `DECISIONS.md`.

**Acceptance criteria**
1. A user protocol can be defined and extended to an existing type.
2. Default implementations run when a type has no override.
3. Re-defining an implementation invalidates caches (verified by observing the
   new behavior without restarting).
4. Built-in operations dispatch through protocol slots where applicable.
5. `PLAN.md` §7's operation list is each demonstrably extensible or explicitly
   documented as non-extensible.

**Verification:** `cargo test`; protocol golden scripts.

**Handoff note:** record the finalized built-in protocol/method names in `D8`.

---

## P10 — Type descriptors and records

**Goal:** Unified nominal type descriptors and fixed-slot records, per
`PLAN.md` §6.

**Scope**
- Type descriptors: name, single parent, metadata, fixed fields/slots, protocol
  implementations, conversion/constructor behavior.
- Records as instances of fielded descriptors; child fields appended; duplicate
  inherited field names and hierarchy cycles/multiple parents rejected.
- `Type/new` delegation: scalar conversion, record construction from map-like
  input or exact-descriptor instance, sequential construction.
- `isa?`, exact-descriptor identity, metadata/protocol redefinition with cache
  invalidation.
- Schema validation explicitly *out of scope* here (P14).

**Out of scope:** Schnell-specific types; schemas.

**Depends on:** P9.

**Decisions:** D8, `PLAN.md` §6.

**Deliverables**
- `src/types.rs` with tests.

**Acceptance criteria**
1. Records construct from map-like values and from exact-descriptor instances.
2. Single inheritance appends fields; duplicate fields and bad hierarchies are
   rejected.
3. `isa?` reflects descriptor identity (not structural equality of layout).
4. Type invocation converts scalars and constructs records/sequentials, raising
   on unsupported conversions.
5. Redefining metadata/protocols on a descriptor invalidates dispatch caches.

**Verification:** `cargo test`; type/record golden scripts.

**Handoff note:** document the descriptor API for the Schnell smoke test.

---

## P11 — Full pattern compiler and shared binding

**Goal:** The complete pattern language of `PLAN.md` §10 and `docs/bind.md`.

**Scope**
- Map destructuring and `:keys` (with defaults and presence semantics).
- Cons patterns, `and`/`or`, `pred`, `guard`.
- Type-head patterns via `isa?` (records/classes).
- Quoted and quasiquoted patterns with `unquote`/`unquote-splicing`.
- `catch` clause patterns wired for P12; `if-match`/`if-let` and stdlib wrappers
  (`when-let`, `while-let`, `cond-let`, `when-match`, `while-match`,
  `cond-match`).
- Fallback helpers for complex patterns; direct register moves for simple ones.

**Out of scope:** hygiene (intentionally unhygienic).

**Depends on:** P6, P8, P10.

**Decisions:** D9, D6, `docs/bind.md`.

**Acceptance criteria**
1. Every pattern form in `docs/bind.md` is implemented and tested.
2. Map patterns honor missing-vs-`nil` presence rules for maps; non-map
   associatives fall back to `get`.
3. `or` picks the first match; `and` requires all; `pred`/`guard` evaluate in
   the binding environment.
4. Quasiquoted patterns bind `unquote` subvalues and splice tails.
5. Complex patterns use the fallback path; simple symbol params still avoid
   environment allocation.

**Verification:** `cargo test`; the `tests/scripts/bind/` suite fully ported
from the C `docs/bind.md` examples.

**Handoff note:** record the fallback-vs-specialized decision boundary.

---

## P12 — Exceptions, handler unwinding, `eval`

**Goal:** `PLAN.md` §9/§13: first-class exceptions, `try`/`catch`/`finally`,
`eval`, and the exception-table unwinder, per `D3`.

**Scope**
- `Exception` value, kind convention, `raise`/`ex-kind`/`ex-message`, standard
  kind set.
- `try` special form with pattern `catch` clauses and `finally`; unwinding
  through frames with pending-close lists; `finally` on normal/throw/return.
- `throw`, `assert`.
- `eval` = read → resolve namespace → macroexpand → compile → execute, with the
  current-namespace and explicit-namespace forms.
- `(gc)` exposed and documented.

**Out of scope:** module loading (P13), multimethods (P14).

**Depends on:** P5, P10.

**Decisions:** D3 (all), D1 (handler table), D7 (`eval` namespace).

**Deliverables**
- Exception support in `vm.rs`; `eval` native; tests.

**Acceptance criteria**
1. `throw` of arbitrary payloads; `catch` binds the payload; rethrow works.
2. Multiple `catch` clauses try patterns in order; unmatched exceptions
   propagate.
3. `finally` runs on normal exit, on throw, and on early `return`.
4. Non-local unwinding restores the stack depth and closes upvalues correctly.
5. `eval` uses the same read/expand/compile/execute path and honors the current
   and explicit namespace forms.
6. Lexical locals are not implicitly visible to `eval` (documented).
7. `assert` raises kind `assert` with the message.

**Verification:** `cargo test`; exception golden scripts; a `finally`+`return`
matrix test.

**Handoff note:** document the `finally` lowering and any known edge cases.

---

## P13 — Embedded modules, `require`, REPL/script CLI

**Goal:** Rust-owned module loading and the full CLI, per `PLAN.md` §14/§17
and `D7`.

**Scope**
- Embedded source modules: Rust resolves modules by name, manages the module
  cache, creates namespaces, compiles and loads source, rejects cyclic
  `require` chains.
- `require` core operation; `ns` `:require` with `:as`, `:refer`, `:rename`;
  `alias`/`refer`/`in-ns`.
- CLI: interactive REPL, `-e`, script execution from the host filesystem;
  embedded standard/core modules.
- `D10` (module embedding/registration API + CLI/REPL contract) recorded.

**Out of scope:** filesystem/OS API for Langsam code; precompiled bytecode
modules.

**Depends on:** P12.

**Decisions:** D10, D7, `PLAN.md` §14/§17.

**Deliverables**
- Module loader, embedded core modules, full CLI; `D10` in `DECISIONS.md`.
- `tests/cli.rs` and `tests/scripts/modules/`.

**Acceptance criteria**
1. `require` loads an embedded module once; repeated requires return the cached
   namespace.
2. Cyclic `require` is an error (not a partial load).
3. `:as`, `:refer`, and `:rename` install correct aliases/refers.
4. The REPL evaluates multiline input and prints `repr` of results; errors are
   reported without crashing.
5. `-e` evaluates and prints; a script path executes and sets the exit code on
   uncaught exceptions.
6. The embedded core library (P5–P12 surface) is loaded at startup.

**Verification:** `cargo test`; CLI integration tests; run the module golden
scripts through the built binary.

**Handoff note:** document the embedded-module registration macro/step.

---

## P14 — Multimethods, hierarchies, schemas, ordered maps

**Goal:** Library-level facilities, per `PLAN.md` §8 and §6/§3.

**Scope**
- Explicit hierarchies: `derive`, `isa?` over hierarchies and type descriptors.
- Multimethods: `defmulti`/`defmethod`, dispatch (exact → ancestors →
  `:default`), ambiguity reporting, preference resolution, generation-based
  caches.
- Schemas: explicit validation/coercion (Malli/Pydantic-like), separate from
  raw record construction.
- `OrderedMap` built from core collections.

**Out of scope:** lazy sequences; persistent collections.

**Depends on:** P10, P12.

**Decisions:** `PLAN.md` §8, D8, D9.

**Deliverables**
- Library modules (Langsam source) + supporting natives; tests.

**Acceptance criteria**
1. Multimethod dispatch follows the exact→ancestor→default order and reports
   ambiguity without a preference.
2. `derive`/`isa?` work for both type descriptors and arbitrary values.
3. Redefining a method invalidates the multimethod cache.
4. Schema validation reports the field and reason; coercion applies documented
   rules.
5. `OrderedMap` preserves insertion order and interoperates with core
   operations.

**Verification:** `cargo test`; golden scripts.

**Handoff note:** list facilities intentionally left as libraries vs. natives.

---

## P15 — Schnell-like end-to-end smoke test

**Status:** rejected (deferred).

**Decision (2026-11-30):** the Schnell-like smoke test is set aside. Schnell
itself is a later, separate effort, and the language is better validated now by
a single comprehensive literate test written against the shipped surface (P16).
The original scope is retained below for when Schnell work resumes.

**Goal:** Validate the language by implementing a small Schnell-like
type/IR/emission library *in Langsam*, per `PLAN.md` §2/§18.15.

**Scope**
- A Langsam library defining a small type hierarchy (via D10 descriptors),
  an IR representation, and an `emit` multimethod dispatching on IR nodes.
- Exercise namespaces, protocols, records, multimethods, patterns, exceptions,
  iteration, and `eval`.
- A CLI script and a test that runs it end-to-end.

**Out of scope:** any actual native code generation; OS integration.

**Depends on:** P13, P14.

**Decisions:** all; this phase validates them.

**Deliverables**
- `modules/` (or `src/core/`) Langsam source for the smoke test.
- `tests/scripts/schnell_smoke.l` + expected output.

**Acceptance criteria**
1. The library defines types, IR nodes, and `emit` methods using only the
   public language surface (no Rust changes required).
2. Emitting a small program produces the expected textual output.
3. At least one exception path and one pattern-matching path are exercised.
4. The whole thing runs from a script through the CLI in a single process.

**Verification:** `cargo test`; `cargo run -- tests/scripts/schnell_smoke.l`.

**Handoff note:** record gaps found in the language that require follow-up
decisions.

---

## P16 — Literate core test (`core_test.l`)

**Goal:** provide one executable, literate specification of the whole language
and standard library. A reader familiar with Clojure should come away with a
complete understanding of Langsam as it exists today, and the file doubles as an
end-to-end test of the entire surface.

**Scope**
- A single `tests/core_test.l` written in literate style: prose comments that
  introduce each area, followed by `assert` forms that pin down behavior and
  call out where Langsam differs from Clojure.
- Cover the reader and readable data; truthiness; the numeric tower and casts;
  strings, chars, and `format`; lists/vectors/maps/buffers/references and
  iteration; equality and comparison; special forms; functions, closures, and
  parameter patterns; the pattern language; macros and quasiquote; protocols;
  type descriptors and records; exceptions and `finally`; `eval` and `gc`;
  namespaces and modules; the core library; and the P14 facilities
  (multimethods, hierarchies, schemas, `OrderedMap`).
- A test harness that runs the file and fails if any `assert` fails.

**Out of scope:** new language features; Schnell (see P15, rejected).

**Depends on:** P1–P14.

**Decisions:** validates `D1`–`D10` and the whole core.

**Deliverables**
- `tests/core_test.l`.
- `tests/core_test.rs` (harness) and a CLI check that the file runs.

**Acceptance criteria**
1. `tests/core_test.l` passes as one script (every `assert` holds).
2. It is added to the test suite and runs under `cargo test`.
3. It is readable end-to-end as a description of the language: each section
   introduces its topic in prose before asserting behavior.
4. It exercises every public special form, native, and library facility,
   including at least one example of each built-in protocol and the P14
   facilities.

**Verification:** `cargo test`; `cargo run -- tests/core_test.l`.

**Handoff note:** note any behavior that is surprising or hard to document,
and any language gaps found while writing the spec.

---

## Post-v1 backlog (not phased)

Deferred by `PLAN.md` §3 and revisited later: precompiled bytecode module
loading; filesystem/OS bindings; streams; prototype inheritance; persistent
collections; hygienic macros; multiple-arity functions; PEG/XML/assembler
libraries; lazy sequences; arena support for Schnell.
