# Implementation Diary

## Purpose

This file is an append-only record of completed implementation work and the decisions resolved during execution. Each entry will include a timestamp. Pending work will be tracked in the `HANDOFF` section at the end of the file.

## 2026-11-30T16:43:36Z — Planning complete, ready for P1

- Reviewed `PLAN.md` against the C implementation (`langsam.c`, `langsam.h`,
  `modules/langsam.l`, `docs/*.md`) and identified the blocking design gaps.
- Drafted `D1`–`D7` in `DECISIONS.md` and received review: **all accepted**, with
  the OPEN items resolved as recorded under "Accepted resolutions of OPEN
  items".
- Derived `PHASES.md` from `PLAN.md` §18 into phases P1–P15, each with scope,
  dependencies, deliverables, acceptance criteria, and verification.
- Noted the deviation that tail calls land in P4 (per `D1`) rather than the
  exceptions phase.
- Recorded working assumptions A1–A5 (crate layout, toolchain, source layout,
  tests, docs) in `PHASES.md`; confirm or amend at the start of P1 and record a
  change as `D11` if amended.
- No implementation code has been written yet.

## 2026-11-30T16:45:09Z — P1 complete

- Assumptions A1–A5 and the crate name `langsam` confirmed by the reviewer; no
  change needed, so `D11` was not created.
- Created the Cargo crate `langsam` (library + binary), `std`-only:
  - `Cargo.toml`, `.gitignore`
  - `src/lib.rs` — public surface (`Vm`, `Config`, `Error`, `Result`,
    `Control`, `VERSION`)
  - `src/error.rs` — `Error` (`NotImplemented`/`Message`/`Io`) and the internal
    `Control` enum (empty `Throw` payload until P2)
  - `src/vm.rs` — `Vm::new`/`with_config`/`config`, `Config`, stub `eval_str`
  - `src/main.rs` — `-e`, `--help`, `--version`, script execution, REPL; no
    external argument-parsing crate
  - `tests/cli.rs` + `tests/fixtures/hello.l`
- Acceptance criteria verified:
  - `cargo build` / `cargo test` clean, no warnings; `cargo clippy --all-targets`
    clean (17 tests pass: 10 unit + 7 CLI).
  - `--help` lists `-e` and `SCRIPT`; `--version` prints `langsam 0.1.0`.
  - `-e '(+ 1 2)'` exits 1 with `not implemented: eval_str` (no panic).
  - REPL prints `langsam> ` and exits 0 on EOF; unknown option exits 2.
- No new decisions were required.

## 2026-11-30T17:45:51Z — P2 complete

- Realized `D2` across three new modules plus VM changes:
  - `src/value.rs` — `Copy` `Value` enum (size asserted 16 bytes) and `ObjId`.
    `ObjId` carries a generation field only under `#[cfg(debug_assertions)]`,
    so release builds truly omit it. Identity equality (`eq`) is the
    `PartialEq` impl; floats canonicalize NaN and signed zeroes.
  - `src/heap.rs` — slab `Heap` with free-list reuse, all 16 D2 `Object` kinds
    as storage only, symbol/keyword interning, and stale-handle assertions in
    debug builds.
  - `src/gc.rs` — non-moving mark-sweep `collect(heap, roots)` returning
    `GcStats { live, freed }`; marks explicit roots plus the permanent interned
    symbols/keywords.
  - `src/vm.rs` — `Vm` now owns the heap and a native root stack; added typed
    allocators, `push_root`/`pop_root`, `gc()`, `type_name`, and a `repr` stub.
    `eval_str` now returns `Result<Value>` as planned.
- `src/error.rs` — `Control::Throw` gained its `Value` payload as promised.
- Implementation notes / decisions taken during execution:
  - Interned symbols and keywords are permanent GC roots (a consequence of
    interning); `gensym`-style names will accumulate until revisited.
  - `Object::Map` is placeholder `Vec<(Value, Value)>` storage; P8 replaces it
    with a hash table.
  - `Heap::get`/`get_mut`, `Vm::obj`/`obj_mut`, `alloc_object`, and several
    `Object` variants are `#[allow(dead_code)]` scaffolding for P3+.
- Acceptance criteria verified (39 tests, clippy clean, no build warnings):
  - Value is `Copy`, 16 bytes; `eq` value-based for immediates and identity for
    heap handles.
  - Slab alloc/free round-trips and reuses freed slots.
  - Reachable objects survive; unreachable objects and cycles are reclaimed;
    reachable cycles survive.
  - Pushed roots survive collection; popped roots are reclaimed; interned
    values are never collected.
  - Symbols/keywords intern to the same `ObjId`; strings do not.
  - 10,000-node GC stress test reuses slots without stale-handle assertions;
    a debug-only `#[should_panic]` test proves stale handles are detected.
  - `cargo test --release` also passes (release omits generation tags).
- No new decisions were required; `D1`–`D7` remain `accepted`.

## 2026-11-30T17:51:03Z — P3 complete

- Added `src/reader.rs`: a byte-oriented reader implementing D5 and D4.
  - Trivia: `0x00`–`0x20` whitespace, `;` comments, `#!` shebang at offset 0.
  - Tokens: strict delimiters, symbols with `/`/`.` sugar, keywords (`:k`,
    `:ns/k`, `::k`/`::alias/k` via `ReadContext`), D4 numbers (decimal, `0x`/
    `0b`/`0o`, `u` suffix, floats incl. `1e-3`), strings with escapes
    (incl. `\u{...}`), chars (`#\...` incl. `#\u{...}`), quote/quasiquote/
    unquote/splice and `@` deref sugar, dotted lists, vectors, maps.
  - `read_one`, `read_all`, and `read_exactly_one` (rejects trailing input).
- `Vm` gained `read_string`, `read_string_with`, and `read_all`; `ReadContext`
  is re-exported from the crate root.
- `Error` gained a kinded `Exception { kind, message }` variant with
  `Error::kind()`/`Error::exception`; reader errors use kind `read`. This is
  the P3 bridge to D3.
- `repr` was already implemented in P2 for readable data; P3 validates it.
- Decisions recorded in `DECISIONS.md` under "D5 → P3 clarification":
  `nil`/`true`/`false` are reader literals; whole-token number lexing;
  empty `read-string` is an error; `\xHH` is U+00HH; strict dotted lists;
  insertion-order map repr until P8; default namespace `user`.
- Acceptance criteria verified (52 tests debug / 51 release, clippy clean, no
  build warnings):
  - Every D5 token class parses, including `a/b`, `a.b`, dotted lists,
    `#\newline`, `0xffu`, `1e-3`.
  - Read errors carry kind `read` with descriptive messages; a corpus test
    covers unterminated string/list/vector/map, odd maps, bad escapes, bad
    separators, out-of-range/invalid numbers, missing arguments, and stray
    closers; trailing input is rejected.
  - A 500-seed property test generates readable values, `repr`s them, reads
    them back, and asserts the repr is stable.
  - Map `repr` is deterministic (insertion order).
  - Golden fixtures under `tests/scripts/reader/` are checked by `tests/reader.rs`.
- No superseding decisions were needed; D1–D7 remain `accepted`.

## 2026-11-30T17:54:15Z — P3 correction: symbol `/`/`.` sugar removed

- The reviewer caught a real error in the accepted D5: it carried over the C
  reader's `a/b` ⇒ `(a 'b)` and `a.b` ⇒ `(cons a 'b)` sugar. That is **not** in
  `PLAN.md`: §4 specifies `namespace/name` as a namespace-qualified symbol and
  defers `foo.bar` member syntax, and the C `(cons a 'b)` member-call
  evaluation rule is not part of v2.
- `src/reader.rs` now takes symbols verbatim (`Vm::alloc_symbol(token)`); the
  `symbol_from_token` sugar function was deleted. `a/b` is a qualified symbol,
  `a/b/c` is a plain symbol (protocol-method qualification), `foo.bar` is a
  plain symbol, and `a/`, `...`, `..` are ordinary symbols.
- `D5` was corrected in place with the superseded text retained and a
  "Deliberate changes from C" item added; the P3 clarification list gained
  point 8. No behaviour beyond symbol lexing changed.
- Tests updated: `symbols_are_taken_verbatim` asserts verbatim names; the
  read-error corpus dropped the now-valid `a/b/c`, `a.b/c`, `a/`, `...`, `..`;
  `tests/scripts/reader/sugar.expected` now expects `x/y` and `x.y` verbatim.
- Verified: 52 tests pass, clippy clean, no build warnings.

## 2026-11-30T18:07:22Z — P4 complete

- Added `src/bytecode.rs`: 32-bit instruction encoding (`opcode:u8 | A | B | C`),
  `FunctionProto` (arity, registers, constants, code, upvalue specs, nested
  protos), `UpvalueSpec`, and a disassembler. 29 opcodes (0–28).
- Added `src/compiler.rs`: single-pass, non-optimizing register compiler for
  literals, `quote`, `if`, `do`, `while`, `fn`, calls, `+ - * / mod`,
  `= not= < <= > >=`, `not`, and vector/map literals. Simple stack-discipline
  register allocation; tail position emits `TAILCALL`; upvalues resolved by the
  standard parent-local/parent-upvalue algorithm.
- Extended `src/vm.rs` with the register machine: a contiguous value stack,
  `Frame` records, `CALL`/`TAILCALL`/`RETURN` with frame reuse, `CLOSURE`,
  jumps, `NEWVECTOR`/`NEWMAP`, and the specialized arithmetic/comparison fast
  paths with the `proto` fallback stub. `eval_str` now reads, compiles, and
  executes; `disassemble_str` backs `--dump-bytecode`. `gc()` now marks the
  stack, frame upvalues, and frame prototype constants.
- Changed `Object::Function` to `{ proto: Rc<FunctionProto>, upvalues }` and
  made `Object::trace` visit prototype constants.
- `src/main.rs`: added `--dump-bytecode`; `-e`/script now execute and print the
  result; CLI tests updated from "not implemented" to real evaluation.
- Wrote `docs/20261130-initial-implementation/BYTECODE.md` (the frozen format).
- Fixed two bugs found by the tests: pushed frames stored the *caller's*
  prototype instead of their own (broke nested returns), and the compiler never
  emitted `TAILCALL`.
- Decisions recorded in `DECISIONS.md` under "D1 → P4 clarification": `fn` is in
  P4; upvalues are captured by value (open upvalues deferred to P5); arithmetic
  and comparison are compiler intrinsics for now; no standalone `PROTO` opcode;
  structural `=` deferred to P8; vector/map literals evaluate their elements.
- Acceptance criteria verified (74 tests debug / 73 release, clippy clean, no
  build warnings):
  - literals, arithmetic, comparison, `if`, `do`, `while`, calls, and
    vector/map literals compile and execute; `-e '(+ 1 2)'` prints `3`.
  - wrapping Int/UInt arithmetic and `div`/`mod`-by-zero covered by tests.
  - a 1,000,000-iteration tail loop runs with `peak_frames() <= 2`.
  - non-tail recursion nests and unwinds (1000 frames).
  - non-numeric operands reach the `proto` fallback (asserted by kind).
  - `BYTECODE.md` matches the encoder/decoder (round-trip tests).
  - `--dump-bytecode` prints a disassembly.
- No superseding decisions were needed; D1–D7 remain `accepted`.

## 2026-11-30T18:20:14Z — P5 complete

- Added `src/namespace.rs`: `Namespace` (name, `vars`, `aliases`, `refers`) and
  `Var` (namespace, name, root, macro/private flags, doc).
- `src/heap.rs`: `Object::Namespace(Namespace)` and `Object::Var(Var)`; added
  `Upvalue`/`UpvalueState`; `Object::Function` now holds `Vec<UpvalueRef>`;
  `trace` visits namespace maps, Var roots, and closed upvalue values.
- `src/bytecode.rs`: added opcodes `GETVAR` (29), `SETVAR` (30), `CLOSE` (31).
- `src/vm.rs`:
  - namespace registry + `current_namespace`/`core_namespace` (GC roots);
    `ensure_namespace`, `ensure_var`, `find_var`/`find_alias`/`find_refer`,
    `var_value`/`set_var_value`, `alias_namespace`, `refer_var`.
  - open/closed upvalues: `open_upvalues`, `find_or_create_upvalue`,
    `close_upvalues`; `CLOSURE` captures shared cells; `GETUPVAL`/`SETUPVAL`
    read/write through them; frame `Return`, `TAILCALL`, and `CLOSE` close
    upvalues at the right boundaries.
  - `GETVAR`/`SETVAR` execute; `gc()` marks the namespace registry and closed
    frame upvalues; `repr` renders Vars/Namespaces.
- `src/compiler.rs`:
  - `vm` is now `&mut Vm`; tracks `current_ns`.
  - new forms `let`, `def`, `defn`/`defn-` (hand-rolled), `ns`.
  - D7 resolution: locals → upvalues → qualified `ns/name` (alias or namespace)
    → refers → current namespace Var → `langsam.core` Var → `syntax` error.
  - **Bug fix:** `CALL`/`TAILCALL`/`NEWVECTOR`/`NEWMAP` need consecutive
    registers, but with `let` bindings above `dst` the operands were scattered.
    Added `region_base` so contiguous operations allocate a fresh top region and
    move the result into `dst` when needed.
- Added `CORE.md` (initial P5 surface) and `tests/scripts/programs/` golden
  programs with `tests/programs.rs`.
- Decisions recorded in `DECISIONS.md` under "D7 → P5 clarification" (and the
  D1 P4 note updated): compile-time Var creation, compile-time `ns`, hand-rolled
  `defn`, symbol-only `let` with `CLOSE`, namespaces as GC roots, no `set!` yet.
- Acceptance criteria verified (85 tests debug / 84 release, clippy clean, no
  build warnings):
  - `def` creates/updates a Var; redefinition mutates it.
  - closures capture locals and survive frame return (incl. recursion).
  - `let` binds left-to-right with shadowing and nesting; `CLOSE` is exercised
    by a register-reuse test.
  - `while` can mutate a Var and returns `nil`.
  - locals shadow Vars; qualified names resolve across namespaces.
  - unbound references raise a `syntax` error.
  - `defn` defines a callable function; `-e '(do (defn f [x] (* x x)) (f 9))'`
    prints `81`.
- No superseding decisions were needed; D1–D7 remain `accepted`.

## 2026-11-30T18:26:33Z — D9 drafted; P6 complete

- Drafted `D9` (pattern compilation strategy) in `DECISIONS.md` before starting
  P6, as required by the phase dependency.
- Added pattern opcodes: `BINDFAIL` (32), `LEN` (33), `ELEM` (34), `REST` (35),
  `ISA` (36). Updated `BYTECODE.md` (also backfilled P5's `GETVAR`/`SETVAR`/
  `CLOSE`, which had been missed).
- `src/vm.rs`: implemented the pattern opcodes; `Vm::equal` now compares strings
  by content; `Vm::isa` is a type-name stub; added `allocation_count` and
  `Heap::allocations`.
- `src/compiler.rs`: a shared pattern compiler used by `let`, `fn` parameters,
  `if-let`, and `if-match`:
  - symbol patterns bind directly (no copy/allocation) at the top level, or copy
    into a fresh register when nested;
  - literal patterns use `EQ` + `JMPIFNOT`;
  - vector patterns use `LEN`/`ELEM`/`REST` with required/`&opt`/`&` sections;
  - `&opt` defaults are evaluated in the binding scope and can reference earlier
    bindings; presence flags bind a local and are set `true`/`false`;
  - type-head `(Type p)` uses `ISA`;
  - failures abort (`let`/`fn`) or run the else branch (`if-match`).
- Fixed two bugs found while testing: `sequence_elem` mishandled vectors for
  index >= 1, and `&opt` presence flags were not bound as locals.
- Added P6 tests (including an allocation-count test proving symbol parameters
  allocate nothing) and golden programs `patterns`/`if_match`/`opt`.
- Updated `CORE.md` with the pattern reference and `if-let`/`if-match`.
- Acceptance criteria verified (92 tests debug / 91 release, clippy clean, no
  build warnings):
  - symbol parameters bind with no heap allocation (asserted via
    `allocation_count` across repeated executions);
  - literal patterns match by value and fail otherwise;
  - vector patterns bind positionally, support `&`/`&opt`, and fail on missing
    required positions or non-sequences;
  - `&opt` defaults reference earlier bindings; presence flags are correct;
  - `if-let` short-circuits on falsey rhs; `if-match` falls back only on `bind`
    failures; `if-let` aborts on a binding failure.
- Scope note recorded in `D9`: top-level `&opt`/`&` in a function parameter list
  (optional/rest parameters) is deferred to P11; nested vector patterns in a
  parameter already support them. `def` remains symbol-only until P11.
- `D1`–`D9` remain `accepted`; no superseding decisions were needed.

## 2026-11-30T18:37:50Z — P7 complete

- Added native-function infrastructure: `Object::Native` now carries a
  `fn(&mut Vm, &[Value]) -> Result<Value>` (`heap.rs`), dispatched from
  `CALL`/`TAILCALL` and a new `Vm::call_value`. `install_natives` registers the
  P7 natives in `langsam.core`.
- Refactored `Return` into `return_from_frame`/`ReturnOutcome` so a native in
  tail position can return through the current frame, and made `call_value`
  reentrant-safe (it previously cleared the outer frame stack).
- Compiler: macro expansion before special-form dispatch, `defmacro` (compiles
  and installs the macro immediately), and full `quasiquote` (lists, dotted
  pairs, vectors, maps, splicing, nested quasiquotes) with new opcodes
  `CONS`/`APPEND`/`TOVECTOR` (37–39).
- Native macros/functions: `defn`, `defn-`, `with-gensyms`; natives `gensym`,
  `macroexpand-1`, `macroexpand`, `qualify-symbol`, `resolve-symbol`.
- `defn`/`defn-` are now native macros over `def` + `fn` (D6), replacing the P5
  compiler form; docstrings and `defn-` privacy are recorded on the Var at
  expansion time.
- Promoted `&` **rest parameters** from P11 to P7 (a variadic arity range and
  argument packing), so user macros can take `[x & body]`. `&opt` parameters
  remain P11; D9 carries a superseded-in-part note.
- Fixed a latent P4 bug: `(if c t)` with no else overwrote the then value with
  `nil`.
- Tests: added a P7 suite (macro expansion, quasiquote, variadic params,
  gensym/with-gensyms, `macroexpand`, `defn` macros, symbol qualification) and
  golden fixtures under `tests/scripts/macro/` with a new `tests/macros.rs`.
- Acceptance criteria verified (107 tests debug / 106 release, clippy clean, no
  build warnings):
  1. `defmacro` defines a compile-time binding usable in later forms;
  2. expansion is compile-time and recursive until a non-macro head;
  3. `gensym` is unique and `with-gensyms` binds fresh symbols;
  4. `macroexpand-1` expands one step and `macroexpand` fully;
  5. macros can emit `let`/`fn`/`if` forms that compile;
  6. a self-expanding macro raises a `syntax` error (depth limit).
- Docs updated: `CORE.md` (macros, quasiquote, variadic params, `defn` as a
  macro), `BYTECODE.md` (opcodes 37–39, variadic calling convention),
  `DECISIONS.md` (D9 note + P7 clarifications), `PHASES.md`.

## 2026-11-30T18:48:29Z — P8 complete

- New object kinds (`heap.rs`): `Reference` (a mutable map/vector slot),
  `VectorSlice`/`StringSlice` (shared views), and `Iterator` (snapshot), with GC
  tracing.
- Structural `=` with cycle detection (`cycle` error; identity short-circuits)
  for strings, buffers, lists, vectors, and maps (order-independent).
- Collection engine (`vm.rs`): `get`, `contains?`, `put!`, `del!`, `len`,
  `slice`, `copy`, `deepcopy` (cycle-rejecting), `gep`, `set-ref`, `deref`,
  `iter`, `next`, `apply`, `repr`/`str`/`name`/`format`, and `cons`/`car`/`cdr`/
  `list`/`vector`/`buffer` constructors.
- Mutation: `set!` is a compiler special form (symbol rebinds; non-symbol writes
  through a `Reference`); `swap!`/`inc!`/`dec!` are native macros over
  `set-ref`/`deref`. `gep` returns a `Reference` or `nil` for a missing key.
- Invokable maps, vectors, vector slices, and keywords (`(m :k)`, `(v i)`,
  `(:k m)`).
- Registered arithmetic/comparison (`+ - * / mod = not= < <= > >= not`) as
  first-class core natives (D6) so `apply` and higher-order use work, while the
  compiler keeps its specialized opcodes.
- Maps are insertion-ordered with linear lookup and reject mutable keys (`key`
  error) at `NEWMAP` and `put!`.
- Acceptance criteria verified (123 tests debug / 122 release, clippy clean, no
  build warnings):
  1. vector O(1) get/put; map get/put/del with missing-key `nil` and
     `contains?` presence;
  2. mutable map keys rejected;
  3. `slice` shares storage (writes visible both ways; negative indices);
  4. `copy` shallow, `deepcopy` deep and cycle-rejecting;
  5. `gep` returns a reference; `swap!` uses it; missing keys give `nil`;
  6. documented iteration sequences; exhausted iterators raise;
  7. strings iterate codepoints, buffers bytes;
  8. `=` structural for lists/vectors/buffers/maps with cycle detection.
- Added a P8 unit suite, `tests/collections.rs`, and golden fixtures under
  `tests/scripts/coll/`.
- Docs updated: `CORE.md` (collections/mutation/iteration), `BYTECODE.md`
  (`NEWMAP` key validation), `DECISIONS.md` (P8 clarifications), `PHASES.md`.

## 2026-11-30T19:00:07Z — D8 drafted; P9 complete

- Drafted **D8** (protocols, types, and generic dispatch) in `DECISIONS.md`
  before P9, including the finalized built-in protocol/method table and the
  extensibility matrix for `PLAN.md` §7. Both OPEN items were resolved (names
  accepted; extension table consulted before the fast path).
- Object model: `Object::Type { name, id, parent, fields }`,
  `Object::Protocol { name, methods }`, and invokable
  `Object::Method { protocol, name }`.
- Built-in type descriptors for every value kind, bound to capitalized Vars in
  `langsam.core`; `Vm::type_of` and `isa?` (identity + parent chain).
- `defprotocol`/`extend-type` native macros over `extend*`/`register-default`;
  method Vars and the protocol are created at expansion time so later forms
  resolve them.
- Dispatch resolves the extension table, then the protocol default, then raises
  a `protocol` error; the resolved implementation is memoized in `method_cache`
  keyed by `(protocol, type, method)`.
- Generation counter: `extend*`/`register-default` bump it and clear the cache,
  so redefining an implementation takes effect immediately.
- Built-in operations (`get`/`put!`/`del!`/`contains?`, `len`, `iter`/`next`/
  `deref`, `repr`/`str`/`name`, `slice`) and the compiler's specialized
  arithmetic/comparison/`=` opcodes consult the extension table first, then the
  Rust fast path. `extension_for` early-returns while no extensions exist.
- Added `isa?`, `type`, `type?`, `protocol?`; improved `repr` for
  Type/Protocol/Method.
- Acceptance criteria verified (129 tests debug / 128 release, clippy clean, no
  build warnings):
  1. a user protocol can be defined and extended to existing types;
  2. default implementations run without an override;
  3. redefinition invalidates the dispatch cache (observed in one run);
  4. built-in operations dispatch through protocol slots;
  5. each `PLAN.md` §7 operation is extensible or documented non-extensible
     (truthiness and map-key hashing are non-extensible; conversion is P10).
- Added a P9 unit suite, `tests/protocols.rs`, and golden fixtures under
  `tests/scripts/proto/`.
- Docs updated: `CORE.md` (protocols/types), `DECISIONS.md` (D8 + P9
  clarifications + D8 resolutions), `PHASES.md`.

## 2026-11-30T19:07:32Z — P9 revision: built-in types closed to operation overrides

- Revisited the P9 dispatch model after reviewing when overriding a built-in
  type's protocol implementation is actually useful. The valuable cases are
  *extending* (new protocol → existing type; new type → built-in protocol),
  neither of which needs override semantics; overriding built-ins is a footgun
  with thin demand.
- Demonstrated the hazard: with extension-first dispatch,
  `(extend-type Int Equatable (equal [self other] true))` made `(= 1 2)` true
  while `(get {1 :x} 2)` stayed `nil` (map keys use structural `=`), and
  `(extend-type Vector Indexable (get [self k] :override))` diverged from
  iteration. Two parallel semantics plus a hot-path lookup.
- Change: `Object::Type` gained a `builtin` flag. `extension_for` now returns
  `None` for built-in types, so built-in operations use the fast path and only
  dispatch through protocols for non-built-in types (P10 records) and operand
  types the fast path does not handle. User protocol *methods* still dispatch
  for built-in types (extending an existing type to a new protocol works).
- Updated tests: `builtin_types_are_closed_to_operation_overrides` (fast path
  wins for built-ins) and a white-box
  `user_types_dispatch_through_operation_protocols` (a synthesized non-built-in
  type dispatches `Indexable/get`). Repurposed the `builtin` golden fixture to
  the supported path. 130 tests debug / 129 release, clippy clean, no warnings.
- Docs: superseded D8's "extension table consulted first" resolution with the
  fast-path-first model and a revision note; updated the P9 clarifications and
  `CORE.md`.

## 2026-11-30T19:15:19Z — P10 complete

- **Module organization.** Created `src/protocols.rs` (the P9 deliverable, which
  had been folded into `vm.rs`) and `src/types.rs` (the P10 deliverable), moving
  the P9 protocol/dispatch code and the P9/P10 type/record code into them. `Vm`
  fields used across modules are now `pub(crate)`; `impl Vm` blocks live in each
  module.
- **`Object::Type`** gained `meta: Value`; descriptors now carry name, id,
  single parent, the full field list, metadata, and the `builtin` flag.
- **`deftype`** (native macro): `(deftype Name [fields...])` /
  `(deftype Name Parent [fields...])`. Appends child fields after the parent's,
  rejects duplicate fields and built-in parents, creates the descriptor at
  expansion time, binds the Var, and bumps the generation. Cycles/multiple
  parents are structurally impossible.
- **Records**: `Object::Record { descriptor, fields }`; `get`/`put!`/
  `contains?`/`len` via the field list; fixed slots (`put!` on an unknown field
  raises); structural equality (same descriptor + equal fields, cycle-safe);
  `repr` as `#<Type :field value ...>`.
- **`Type/new` invocation**: user descriptors construct records from a
  map-like value or an exact instance; built-ins convert
  `Int`/`UInt`/`Float`/`Char`/`Boolean`/`String`/`Vector`/`Buffer`/`Symbol`/
  `Keyword`; unsupported conversions raise.
- Added `record?`, `type-name`, `set-type-meta!`, `type-meta`; `Type` is now
  invokable.
- Acceptance criteria verified (143 tests debug / 142 release, clippy clean, no
  build warnings):
  1. records construct from map-like values and exact-descriptor instances;
  2. single inheritance appends fields; duplicate fields and bad parents are
     rejected;
  3. `isa?` reflects descriptor identity (and the parent chain);
  4. type invocation converts scalars/sequentials and constructs records,
     raising on unsupported conversions;
  5. redefining metadata or protocols invalidates the dispatch cache.
- Added P10 tests inside `src/types.rs`, `tests/types.rs`, and golden fixtures
  under `tests/scripts/type/`.
- Docs updated: `CORE.md` (types/records), `DECISIONS.md` (P10 clarifications),
  `PHASES.md`.

## 2026-11-30T19:28:17Z — P11 complete

- Extended the P6 pattern compiler to the full `docs/bind.md` language:
  - **map patterns** `{pat key}` and `{:keys [a (b default)]}`, guarded by
    `associative?`, with exact map presence via `key-present?` (a present `nil`
    keeps its value; non-map associatives fall back to `get`);
  - **`cons`**, **`and`**, **`or`**, **`pred`**, **`guard`**;
  - **type heads** via `isa?` (now accepts a type descriptor, a symbol naming
    one, or a bare name, walking the P10 parent chain);
  - **quoted/quasiquoted patterns** with `unquote`/`unquote-splicing`.
- `or` pre-allocates one register per name across branches so the successful
  branch's bindings reach the enclosing scope; each non-final branch jumps over
  the rest on success.
- Calling convention: `FunctionProto` gained `max_arity`; functions with
  `&opt`/`&` receive their arguments packed into a list at `R[0]` and bind the
  parameter vector as a pattern (arity `required..=required+optional`, or
  `>= required` with `&`). Required-only parameters keep direct register
  binding (criterion 5).
- `def` now accepts patterns (bindings become Vars); the shared binder also
  supports `catch` clause patterns for P12.
- Added stdlib wrappers `when-let`, `while-let`, `when-match`, `while-match`,
  `cond-let`, `cond-match` as native macros.
- Resolved D9's OPEN items: `_` stays an ordinary symbol; failures raise `bind`
  and invalid syntax raises `syntax`.
- Acceptance criteria verified (154 tests debug / 153 release, clippy clean, no
  build warnings):
  1. every pattern form in `docs/bind.md` is implemented and tested;
  2. map patterns honour missing-vs-`nil` for maps; non-maps fall back to `get`;
  3. `or` picks the first match, `and` requires all, `pred`/`guard` evaluate in
     the binding scope;
  4. quasiquoted patterns bind `unquote` subvalues and splice tails;
  5. complex patterns use the direct fallback paths; simple symbol params still
     avoid allocation.
- Added a P11 unit suite, `tests/bind.rs`, and golden fixtures under
  `tests/scripts/bind/` porting the `docs/bind.md` examples.
- Docs updated: `CORE.md` (pattern reference, parameters, wrappers),
  `DECISIONS.md` (D9 resolutions + P11 clarifications), `PHASES.md`.

## 2026-11-30T19:47:41Z — P12 complete

- **Exception model (D3):** `Error::Thrown(Value)` carries an in-flight payload
  (`Error` no longer derives `PartialEq`/`Eq`). Rust failures (`get`, `cast`,
  `div`, …) convert to a `(kind . message)` payload; explicit `throw` raises the
  given value (unwrapping an `Exception`). First-class `Exception` values gained
  `deref`, `repr`/`str` delegation, and `(Exception x)` construction.
- **Exception table + unwinder:** each `FunctionProto` has
  `handlers: [{start, end, target, register}]`. `run` now sets up the entry frame
  and dispatches uncaught errors; `run_frame` executes instructions and keeps
  `Frame.pc` current; `dispatch_exception` unwinds to its floor (closing
  upvalues) and deposits the payload. Fixed a bug where nested handlers sharing a
  `start` selected the outer one — `find_handler` now picks the innermost range.
- **`try`/`catch`/`finally`:** compiler special form lowering to the table.
  Catch clauses are the D9 pattern language, tried in order; `finally` runs on
  normal completion, `throw`, and `return` via a reserved pending-action
  register and a shared finally block with a dispatching epilogue.
- **`return`:** added as a compiler special form (per P12's finally-on-return
  criterion), documented as a D6 clarification. Evaluates into a per-function
  return slot, runs every enclosing finally, then returns.
- **`eval`, `gc`, `assert`, `raise`, `ex-kind`, `ex-message`:** `eval` swaps the
  current namespace and runs the normal read/expand/compile/execute path (lexical
  locals are not visible); `assert` is a native macro raising kind `assert`; `gc`
  returns the freed count.
- **Re-entrancy:** `execute` no longer clears all frames, so `eval` (and macro
  calls) can run inside an active `run`; `run`'s dispatcher stops at its own
  floor so an eval'd throw propagates as a value to the caller's `try`.
- Acceptance criteria verified (168 tests debug / 167 release, clippy clean, no
  build warnings):
  1. `throw` of arbitrary payloads, `catch` binds the payload, rethrow works;
  2. multiple catch clauses try patterns in order; unmatched exceptions
     propagate;
  3. `finally` runs on normal exit, throw, and early `return`;
  4. unwinding restores the stack depth and closes upvalues (tests assert both);
  5. `eval` uses the shared pipeline and honors current/explicit namespaces;
  6. lexical locals are not visible to `eval` (documented + tested);
  7. `assert` raises kind `assert` with a message.
- Added a P12 unit suite, `tests/exceptions.rs`, and golden fixtures under
  `tests/scripts/exception/`.
- Docs updated: `BYTECODE.md` (exception table), `CORE.md` (special forms,
  exceptions section), `DECISIONS.md` (D3 resolutions, D6 `return`, P12
  clarifications), `PHASES.md`.

## 2026-11-30T21:28:50Z — P13 complete

- **Module registry (D10):** `Vm` gained `embedded` (name -> embedded source),
  `module_cache`, and `loading`. `register_module`, `require`, and `load_core`
  are public; `register_embedded_modules` registers `langsam.core` from
  `src/core.l` (via `src/embedded.rs`) and the `MODULES` table. `Vm::new` loads
  the core library at startup and panics only if it fails to compile.
- **`require`:** cache hit returns the namespace; a name already loading raises
  `require` `cyclic require: a -> b -> a`; an unknown module raises `require`
  `module not found: X`; otherwise it creates the namespace, saves/restores
  `current_namespace`, compiles and executes the source, and caches on success.
- **`ns` `:require`:** compile-time processing of `[module :as … :refer […]
  :rename {…}]` specs, sharing `apply_require_options` with the `require`
  native. Added `in-ns`/`alias`/`refer`.
- **Core library (`src/core.l`):** predicates, `and`/`or`, `when`/`unless`/
  `cond`/`case`, `->`/`->>`/`as->`/`doto`, `identity`/`min`/`max`, `count`/
  `map`/`filter`/`reduce`/`each`/`some`/`every`/`concat`/`reverse`/`sort`/
  `keys`/`vals`/`range`/`for`/`member?`, `declare`/`def-`/`defrecord`.
  Bootstrap lessons: macro bodies can use only natives/special forms/other
  macros (library functions are not available at expansion time), and `declare`
  is a native macro that does not emit a runtime `def` (which would clobber a
  compile-time-installed macro).
- **Natives added:** `nreverse`, `eq`, `cmp`, `read-string`, `symbol`,
  `keyword`, `require`, `in-ns`, `alias`, `refer`.
- **Reader:** unterminated forms now return a distinct `Error::Incomplete`.
- **CLI:** the REPL buffers lines until the accumulated source is complete
  (prompting `... `), prints `repr` of results, and reports errors without
  exiting; `-e` and scripts exit 1 on uncaught exceptions.
- Acceptance criteria verified (182 debug / 181 release tests, clippy clean, no
  build warnings):
  1. `require` loads once and returns the cached namespace;
  2. cyclic `require` is an error (no partial load);
  3. `:as`/`:refer`/`:rename` install the right aliases/refers;
  4. the REPL handles multiline input and errors without crashing;
  5. `-e` evaluates and prints; scripts set the exit code on uncaught
     exceptions;
  6. the embedded core library is loaded at startup.
- Added `src/core.l`, `src/embedded.rs`, `tests/modules.rs`, `tests/core.rs`,
  CLI tests, `tests/fixtures/boom.l`, and golden fixtures under
  `tests/scripts/{core,modules}/`.
- Docs updated: `CORE.md` (modules, core library, CLI sections), `DECISIONS.md`
  (D10 accepted + P13 clarifications), `PHASES.md`.

## 2026-11-30T21:44:31Z — P14 complete

- **Library modules.** Added embedded modules `langsam.multimethod`
  (`src/modules/multimethod.l`), `langsam.schema` (`src/modules/schema.l`), and
  `langsam.ordered-map` (`src/modules/ordered_map.l`). `src/core.l` requires and
  refers their public names so they are available unqualified.
- **Hierarchies:** `make-hierarchy`/`derive`/`isa?` over mutable
  `{child [parent...]}` maps; each multimethod carries its own hierarchy.
- **Multimethods:** `defmulti`/`defmethod`/`multimethod?`, `add-method`,
  `prefer-method`. Dispatch is exact → ancestors via `isa?` → `:default`, with
  `invoke` ambiguity errors unless a preference wins. `add-method`/
  `prefer-method` clear the resolve cache. Methods/cache are lists of
  `[dispatch-value method]` pairs (a map can't key a mutable vector).
- **`isa?` split:** the native type check is now `type-isa?`; `isa?` is the
  library function (type + hierarchy). Core predicates call `type-isa?`.
  `resolve_var_in` also falls back to `langsam.core`'s refers, so a facility
  referred into core resolves everywhere (a small extension to the D7 order).
- **Schemas:** `validate`/`valid?`/`coerce` over type descriptors,
  `[:vector S]`, `[:map [:k S] ...]`, `[:or S ...]`, `[:enum v ...]`; failures
  raise kind `schema` naming the location and reason; documented coercion rules.
- **`OrderedMap`:** a nominal record over a core map (core maps are already
  insertion-ordered, a P8 divergence from `PLAN.md` §5), interoperating via
  `Indexable`/`Sized`/`Iterable`/`Showable`.
- Acceptance criteria verified (191 tests, clippy clean, no build warnings):
  1. dispatch order exact→ancestor→default with ambiguity reporting;
  2. `derive`/`isa?` for type descriptors and arbitrary values;
  3. redefining a method invalidates the cache;
  4. schema validation reports field and reason; coercion follows the rules;
  5. `OrderedMap` preserves insertion order and interoperates with core ops.
- Added `tests/p14.rs` and golden fixtures under `tests/scripts/p14/`
  (multimethod, hierarchy, ambiguity, cache, schema, ordered_map).
- Docs updated: `CORE.md` (P14 sections), `DECISIONS.md` (P14 clarifications),
  `PHASES.md`.

## 2026-11-30T22:02:13Z — P16 complete (P15 rejected)

- **P15 rejected/deferred.** Schnell is a later, separate effort. The phase is
  marked `rejected` in `PHASES.md` with its original scope retained.
- **P16 added and done.** A single literate, executable specification:
  `tests/core_test.l`. Prose introduces each area and `assert` forms check it;
  a Clojure-familiar reader gets a complete tour of the shipped language. It
  returns `:core-test-passed`.
- **Coverage:** reader/scalars/collections/quote sugar/readability; truthiness;
  the numeric tower, casts, and comparison; strings/chars/`format`; lists,
  vectors, maps, buffers, references, iteration, `apply`, copying; `if`/`do`/
  `let`/`while`/`set!`; functions, closures, arity, `&`/`&opt`; the full pattern
  language; macros, `gensym`/`with-gensyms`, `macroexpand`, `resolve-symbol`;
  all built-in protocols (Equatable/Comparable/Arithmetic/Indexable/Sized/
  Iterable/Iterator/Invokable/Showable/Sliceable); type descriptors, records,
  inheritance, metadata; exceptions, `finally`, `return`, `assert`; `eval` and
  `gc`; namespaces, `ns :require` (`:as`/`:refer`/`:rename`), `alias`/`refer`/
  `in-ns`; the core library; and multimethods/hierarchies/schemas/`OrderedMap`.
- **Bug found and fixed.** `eval_forms` held the pending forms and the running
  result in Rust locals that `(gc)` could not see, so a form's `(gc)` collected
  the forms still to come (a stale-`ObjId` panic). `eval_forms` now registers
  them as native roots; the harness roots its pre-read forms too.
- **Finding (documented).** `copy` of a `VectorSlice` returns the view
  unchanged, so `=` against a `Vector` is false; the spec materializes slices
  with `(Vector (map ...))`.
- Acceptance criteria met: the file passes as one script; it is in the suite
  (`tests/core_test.rs`) and exercised through the CLI
  (`cargo run -- tests/core_test.l` -> `:core-test-passed`); it reads
  end-to-end as a description of the language; and it exercises every special
  form, native, and library facility, including each built-in protocol and the
  P14 facilities.
- Files: `tests/core_test.l`, `tests/core_test.rs`, a CLI test in
  `tests/cli.rs`; a GC-rooting fix in `src/vm.rs`.
- Docs: `PHASES.md` (P15 rejected, P16 added/done), `CORE.md` (pointer to the
  spec), `DECISIONS.md` (P16 clarifications), this diary.

## HANDOFF

- **Next action:** none planned. All phases P1–P16 are `done` except P15, which
  is `rejected` (deferred until Schnell work resumes). Further work would be new
  phases, not part of the current plan.
- **Surprising / hard-to-document behavior** found while writing the spec:
  - `copy` of a `VectorSlice` returns the view unchanged (`=` vs a `Vector` is
    false); use `(Vector (map ...))` to materialize.
  - Lists do not support `get`/`slice`; walk them with `car`/`cdr` or iterate.
  - `slice` of a string returns a `StringSlice` view; use `str` to get a String.
  - `get`/`slice` are type-strict: a `StringSlice` is not `=` to a `String`.
  - `or` returns the last falsey value (e.g. `(or nil false)` is `false`), as in
    Clojure.
  - Relating two *type descriptors* requires an explicit `derive` hierarchy;
    `type-isa?` compares a *value* against a type descriptor.
  - `buffer` builds from integer/string bytes (`(buffer 1 2 3)`), not from a
    vector or a size.
- Keep `tests/core_test.l` in sync when language behavior changes; it is the
  executable spec.
