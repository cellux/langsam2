# Design Decisions

## Purpose

This file records the design decisions that shape the implementation across multiple phases. Decisions remain in force until explicitly superseded; superseded decisions are retained and linked to the decision that replaces them.

## Review Gate

Status values: `proposed`, `accepted`, `superseded`.

`D1`–`D7` were reviewed and **accepted**; their OPEN items were resolved by the
reviewer (see each decision). `D8`–`D10` have since been drafted and
**accepted**. Accepted decisions must not be changed without a superseding
decision.

### Accepted resolutions of OPEN items

- **D1:** tail calls mandatory from the VM phase; small-integer immediates
  inline; exception-table + handler-stack model accepted.
- **D2:** `&mut Vm` access discipline; `(gc)` is the only trigger in v1; no
  finalizers in v1.
- **D3:** C's standalone `catch` dropped; `try` clause shape accepted;
  `finally` runs on early `return` and `throw`.
- **D4:** Int/UInt mixing raises `cast`; `=` is type-strict; no separate `==`.
- **D5:** `::name`/`::alias/name` resolution accepted; `#\...` char syntax
  accepted; block/datum comments deferred; `read-string` rejects trailing
  forms.
- **D6:** `defn`/`defn-` are macros; `ns` is a special form, `require` is a
  native function; core names as proposed (`mod`, `len`).
- **D7:** `-` prefix is the private convention; unbound Var is a `syntax`
  error; cyclic `require` is an error.

Decisions that are *not* blocking the start of the project and will be drafted
before their phases:

- `D8` – Protocol/type-descriptor API and built-in protocol list (before phase 9).
  **Drafted and accepted.**
- `D9` – Pattern-compilation strategy and binding bytecode (before phase 11).
  **Drafted and accepted** (before phase 6).
- `D10` – Module embedding/registration API and CLI/REPL contract (before phase 13).
  **Drafted and accepted.**

The proposals are grounded in the current C implementation
(`langsam.c`, `langsam.h`, `modules/langsam.l`, `docs/*.md`), but v2 is not
required to preserve compatibility. Where a proposal deliberately diverges from
C, that is called out as a **change**.

---

## D1. Bytecode instruction set and VM calling convention

**Status:** accepted
**Blocks:** §18 step 4 onward (compiler/VM); informs steps 2, 5, 12.
**Related:** D2 (Value/GC), D3 (exceptions), D9 (patterns).

### Decision

- **Machine:** register-based, executing over one contiguous VM value stack.
  Each call frame is a fixed-size register window on that stack. Locals live in
  registers; there are no environment maps on the fast path.
- **Instruction word:** fixed 32 bits, `opcode:u8 | A:u8 | B:u8 | C:u8`, with
  extended forms where `B,C` together form a 16-bit immediate or constant-pool
  index. No variable-length encoding in v1. Register indices are `u8`; frame
  size is `u16`.
- **Constant pool:** per-function `Vec<Value>` indexed by `u16`. Holds literals
  (strings, quoted data, large numbers) and nested function prototypes.
- **Calling convention (Lua-style):**
  - `CALL A B C`: callee in `R[A]`, arguments in `R[A+1 .. A+B]`. On return, `C`
    results (default 1) are written starting at `R[A]`.
  - Callee frame base is `A+1`; the arguments are its first `B` registers.
  - `RETURN A B`: return `B` values starting at `R[A]`.
  - `TAILCALL A B`: reuse the current frame (proper tail calls).
- **Upvalues:** Lua-style *open upvalues* pointing into the caller's register
  window, closed when the defining frame returns. `CLOSURE` captures upvalues
  from the enclosing prototype.
- **Vars/globals:** resolved at compile time to a `Var` object stored in the
  constant pool; `GETVAR`/`SETVAR` take that pool index. No runtime name lookup
  on the hot path.
- **Control flow:** `JMP`, `JMPIF`, `JMPIFNOT` (truthiness), `EQ`/`LT`/`LE`
  producing boolean registers, `TEST`.
- **Exceptions:** per-function exception table (`pc` range → handler `pc`,
  stack depth, pending-close list) plus a VM handler stack. See D3.
- **Protocol dispatch:** specialized opcodes for common built-ins, generic
  `PROTO` fallback, generation-tagged per-opcode caches (later phase).
- **Tail calls:** implemented from the start of the VM phase, not retrofitted.
- **Portability:** the bytecode *format* (opcode numbers, little-endian
  operands, tagged constant pool) is documented in `BYTECODE.md` so a later
  Grund/Schnell implementation can reproduce it. Serializing/loading precompiled
  bytecode remains a non-goal for v1.

### Draft v1 opcode table

| Group | Opcodes |
|---|---|
| Loads/moves | `MOVE`, `LOADK`, `LOADNIL`, `LOADBOOL`, `LOADINT`, `LOADFLOAT` |
| Globals | `GETVAR`, `SETVAR`, `DEFVAR` |
| Upvalues | `GETUPVAL`, `SETUPVAL`, `CLOSURE` |
| Collections | `NEWVECTOR`, `NEWMAP`, `NEWBUFFER`, `GET`, `GETI`, `PUT`, `PUTI`, `DEL`, `LEN`, `SLICE` |
| Arithmetic | `ADD`, `SUB`, `MUL`, `DIV`, `MOD`, `NEG`, `ADDI`, `SUBI` |
| Comparison | `EQ`, `NE`, `LT`, `LE`, `GT`, `GE`, `CMP` |
| Logic/jumps | `NOT`, `TEST`, `JMP`, `JMPIF`, `JMPIFNOT`, `JMPIFNIL` |
| Calls | `CALL`, `TAILCALL`, `RETURN`, `RETURN0`, `RETURN1` |
| Iteration | `ITER`, `NEXT` |
| Exceptions | `THROW` (handler table handles catch/finally) |
| Protocol | `PROTO` |
| Misc | `NOP`, `CONCAT` |

### Rationale

Fixed-width 32-bit instructions decode quickly and port cleanly; a register
machine matches the plan's requirement and avoids the environment-map overhead
of the C AST walker. The Lua calling convention is well understood and makes
tail calls and upvalues natural.

### Alternatives considered

- Variable-length byte encoding (JVM-like): rejected for v1 as unnecessary
  complexity.
- Stack VM: rejected; plan mandates register-based.
- NaN-boxing the `Value`: deferred as a later optimization (D2).

### OPEN

1. Is `TAILCALL` mandatory in v1, or may it be deferred if it threatens the
   schedule? (Recommendation: mandatory — needed for the Schnell smoke test.)
2. Should small-integer immediates be inline (`ADDI`) or always via constant
   pool? (Recommendation: inline.)
3. Confirm the exception-table + handler-stack model (D3) is acceptable before
   the VM phase.

### P4 clarification (recorded during implementation)

The bytecode format is frozen in `BYTECODE.md`. The following were decided while
implementing P4; they are additive clarifications.

1. **`fn` is implemented in P4.** The P4 scope lists "function calls" and the VM
   scope lists `CALL`/`TAILCALL`/`CLOSURE`, but the only way to obtain a function
   value is `fn`, and the P4 acceptance criteria require tail and non-tail
   recursion. `fn` therefore takes a vector of symbol parameters only (no
   destructuring, `&`, or `&opt`; those are P6) and supports upvalue capture.
2. **Upvalues are captured by value (closed) in P4.** `D1` describes Lua-style
   *open* upvalues sharing a mutable cell with the enclosing frame. That is only
   observable once `set!`/`let` exist, so P4 closes over the value at `CLOSURE`
   time; `SETUPVAL` is encoded but not emitted. Shared open upvalues were
   implemented in P5 (see `D7` → P5 clarification).
3. **Arithmetic and comparison are compiler intrinsics in P4.** `+ - * / mod`,
   `= not= < <= > >=`, and `not` compile to specialized opcodes. They become
   core natives with protocol dispatch in later phases; the compiler may keep
   emitting the specialized opcodes for these names.
4. **No standalone `PROTO` opcode.** The P4 protocol hook is the inline fallback
   taken by the specialized arithmetic/comparison opcodes for non-numeric
   operands (a stub raising `proto`). A generic `PROTO` instruction arrives with
   P9.
   - *Superseded (20261218):* P9 implements real protocol dispatch for these
     operands; the fallback now raises `protocol`. The `proto` kind was a P4-era
     abbreviation of it. See `docs/20261218-protocol-error-kind/`.
5. **Structural `=` is deferred to P8.** `EQ` uses identity/equivalence (`eq`) in
   P4; structural comparison of collections is completed with the collection
   phase.
6. **Vector and map literals evaluate their elements**, matching the C
   implementation's `Vector`/`Map` `eval` methods (the reader's literals are not
   self-evaluating data).

---

## D2. Value representation, ownership, and GC

**Status:** accepted
**Blocks:** §18 steps 2 and every later module (the signature of the whole
runtime depends on it).
**Related:** D1, D3.

### Decision

- **`Value` is `Copy`** and holds either an immediate scalar or a heap handle:
  ```rust
  #[derive(Clone, Copy)]
  enum Value {
      Nil,
      Bool(bool),
      Int(i64),
      UInt(u64),
      Float(f64),
      Char(char),
      Ref(ObjId), // every heap-allocated value
  }
  ```
  `ObjId` is a `u32` slab index. A debug-only generation tag may be added to
  catch stale handles; release builds omit it.
- **Heap:** `Heap { objects: Vec<Option<Object>>, free: Vec<u32>, ... }`.
  `Object` is an enum: `String`, `Buffer`, `Symbol`, `Keyword`, `Cons`,
  `Vector`, `Map`, `Record`, `Function`, `Native`, `Type`, `Protocol`,
  `Namespace`, `Var`, `Exception`, `Foreign`.
- **Mutation discipline:** all heap access goes through `&mut Vm`
  (`vm.obj(id)` / `vm.obj_mut(id)`); long-lived `&mut` references to objects are
  not handed out. This removes the need for `RefCell` on every object and keeps
  GC simple.
- **GC:** non-moving mark-sweep.
  - Roots: VM register window, frame stack, constant pools, open upvalues,
    namespace/Var tables, module cache, the native root stack
    (`push_root`/`pop_root`), and any temporaries held across allocation inside
    native code.
  - Trigger: explicit `(gc)` only in v1, matching `docs/semantics.md`.
    A configurable allocation threshold may be added later without changing the
    model.
  - No finalizers in v1. `Foreign` values are opaque and not released
    automatically; this is documented as a limitation to revisit before OS
    integration.
- **Interning:** symbols and keywords are interned by name; `eq` on them is
  identity. Strings are not interned.
- **`eq`:** immediates by value; heap values by `ObjId` identity.
- **`=`:** structural per `PLAN.md` §5, with cycle detection that raises rather
  than recursing.
- **Strings:** immutable, UTF-8-validated; byte length stored, codepoint count
  optionally cached. Codepoint indexing may be O(n).

### Rationale

A non-moving tracing collector with explicit roots and no Rust-stack scanning is
exactly what the plan specifies; `Copy` values keep registers and bytecode
simple and mirror the C `LV` model without the type-table indirection.

### Alternatives considered

- `Rc<RefCell<...>>`: rejected — not a tracing collector and leaks cycles.
- Per-VM arena / bump allocation with a copying collector: rejected for v1
  (non-moving chosen).
- NaN-boxing `Value` into 8 bytes: deferred; the enum is the correctness-first
  representation per `PLAN.md` §16.

### OPEN

1. Is the `&mut Vm` access discipline acceptable, or do you want interior
   mutability (`RefCell`) for ergonomics in native code? (Recommendation:
   `&mut Vm`.)
2. Should `(gc)` stay the only trigger in v1? (Recommendation: yes.)
3. Confirm that no finalizers is acceptable for v1.

---

## D3. Exception model

**Status:** accepted
**Blocks:** §18 steps 4/5/12; the VM's unwinding design (D1).
**Related:** `PLAN.md` §13, D1, D9 (catch patterns).

### Decision

- **First-class `Exception` heap value** carrying an arbitrary `payload: Value`.
  `(throw x)` wraps a non-`Exception` `x` in an `Exception`; throwing an
  `Exception` rethrows it. `catch` binds the payload.
- **Kind convention:** the payload is conventionally a cons `(kind . detail)`
  where `kind` is a `Symbol` (or `Keyword`). Helpers: `raise`, `ex-kind`,
  `ex-message`. `ex-kind` returns `(car payload)` when the payload is a cons
  with a symbol/keyword car, else `nil`.
- **Standard kinds** (canonical set; superset of the C kinds, minus
  opword/proto-specific ones):
  `syntax`, `read`, `cast`, `bind`, `eval`, `invoke`, `get`, `put`, `del`,
  `len`, `iter`, `deref`, `slice`, `div`, `mod`, `add`, `sub`, `mul`, `cmp`,
  `name`, `repr`, `apply`, `require`, `assert`, `throw`, `type`, `arity`, `gc`.
- **`try` special form** (a deliberate change from C's standalone `catch`):
  ```lisp
  (try body*
       (catch pattern handler*)*
       (finally body*)?)
  ```
  - `catch` and `finally` are clauses, not standalone forms.
  - Each `catch` takes a binding pattern (the shared D9 pattern language)
    matched against the exception payload.
  - `finally` runs on every exit path: normal, throw, and return.
  - If no `catch` matches, the exception propagates.
- **`assert`:** raises `assert` with a message.
- **VM mechanism:** per-function exception table plus a VM handler stack (D1).
  `finally` is lowered via a pending-close list on the frame; the unwinder runs
  pending closes before transferring control.
- **No exception wrappers on success:** internally the VM uses a `Result`/
  `Control` enum; Langsam exceptions are produced only at language boundaries.

### Rationale

Retains the plan's "arbitrary exception payloads" while giving `try`/`catch`/
`finally` a single, pattern-based shape that reuses the shared binding language.
Keeping kinds as a convention (not a closed enum) preserves extensibility.

### Alternatives considered

- Keep C's `(catch expr handler-fn)` where the handler is a function: rejected
  in favor of pattern clauses, which the plan calls for.
- A closed `enum Kind`: rejected; payloads are arbitrary values.

### OPEN

1. Accept dropping the standalone C `catch` form? (Recommendation: yes.)
2. Is the `try` clause shape above what you want, or do you prefer Clojure's
   `(try ... (catch Kind e ...) (finally ...))` with a type/kind head?

### Resolutions (P12)

1. **The standalone `catch` form is dropped.** `catch`/`finally` exist only as
   `try` clauses.
2. **The clause shape stands** (`(catch pattern handler...)`), reusing the D9
   pattern language rather than a type/kind head. Implemented as a compiler
   special form with a per-function exception table and non-local unwinding
   (D1), not as the C macro-over-`catch` desugaring.
3. Confirm that `finally` must run on early `return` as well as `throw`
   (Recommendation: yes; this is the hardest part to test).

---

## D4. Numeric tower

**Status:** accepted
**Blocks:** §18 step 4 (arithmetic bytecodes) and step 3 (number literals).
**Related:** D5 (reader).

### Types

`Int` (`i64`, wrapping), `UInt` (`u64`, wrapping), `Float` (`f64`).

### Literals (see also D5)

- Decimal integers; `0b`/`0o`/`0x` radix prefixes; optional leading `-`.
- `u`/`U` suffix produces `UInt` (e.g. `0xffu`). **Change:** C has no `UInt`.
- Floats: `D+ . D+ (e[+-]D+)?`, and **exponent-without-fraction** `1e3`,
  `1.5e-3`. **Change:** the C reader only forms a float on `.`, so `1e3` would
  misread; v2 fixes this.

### Promotion for `+ - * / mod`

| Left \ Right | Int | UInt | Float |
|---|---|---|---|
| **Int** | Int | *see OPEN 1* | Float |
| **UInt** | *see OPEN 1* | UInt | Float |
| **Float** | Float | Float | Float |

Int/UInt arithmetic wraps. Float arithmetic is IEEE except for division below.

### Division and modulo

- `Int / Int` truncates toward zero; divide-by-zero raises `div`.
- `Float / 0.0` raises `div` (keeps C behavior, not IEEE `inf`).
- `mod` uses truncated remainder (`%`); modulo-by-zero raises `mod`; float
  `mod` is `fmod`.

### Comparison

- Cross-type numeric comparison is allowed. If either operand is `Float`,
  compare as `f64`; `Int` vs `UInt` compares mathematically (negatives sort
  first).
- NaN has a total order: `NaN` sorts after all numbers and `cmp(NaN, NaN) = 0`
  (keeps C behavior).

### Equality

- `=` is **type-strict**: `(= 1 1.0)` is `false`, `(= 1 1u)` is `false`.
  `eq` is the fast path. **OPEN 2.**
- Within `Float`, NaNs are canonicalized (all equal) and signed zeroes are
  equal, per `PLAN.md` §5.

### Casts (type invocation)

`(Integer x)`, `(UInt x)`, `(Float x)` follow the C rules: `nil` → `0`,
`Boolean` → `0`/`1`, `String` parsed (radix-aware for ints), `Float` → `Int`
rounds half away from zero with range/NaN/inf checks. Out-of-range or
unparseable conversions raise `cast`.

### Hashing

Must be consistent with `=`. `Float` canonicalizes NaN and `-0.0`. `Int`,
`UInt`, and `Float` occupy distinct hash domains (since they are not `=`).

### OPEN

1. **Int/UInt mixing.** Recommendation: raise `cast` and require an explicit
   conversion. Alternative: promote to `Int`. This is the main open numeric
   question.
2. **`=` type strictness.** Recommendation: strict (`1 ≠ 1.0`), matching C.
   Alternative: numeric `=` that compares across types. Confirm.
3. Do you want an explicit `==` numeric-equality operator in addition to
   structural `=`? (Recommendation: no.)

---

## D5. Reader grammar

**Status:** accepted
**Blocks:** §18 step 3.
**Related:** `docs/quote.md`, `docs/semantics.md`, D4.

### Lexical rules

- **Whitespace:** bytes `0x00`–`0x20` (keeps C). Multibyte UTF-8 bytes are
  ≥ `0x80`, so this is safe.
- **Line comment:** `;` to end of line. **Shebang:** `#!` only at byte offset 0.
- **Delimiters:** whitespace, `( ) [ ] { }`, `"`, `;`, and the macro characters
  `'`, `` ` ``, `,`, `@`. **Change:** C treats `'`, `` ` ``, `,`, `@`, and `"`
  as symbol constituents mid-token; v2 makes them delimiters everywhere.
- **Opwords removed:** `%` is an ordinary symbol character (`PLAN.md` §3).

### Tokens

- **Symbol:** a non-delimiter run, taken verbatim as the symbol name. `/` and
  `.` are ordinary symbol characters. `namespace/name` is a namespace-qualified
  symbol resolved at compile time (D7); `foo.bar` member syntax is deferred
  (`PLAN.md` §4). No reader-level sugar is applied.
  - *Superseded (20261218):* symbols now store separate namespace and
    local-name components parsed by the shared qualification grammar. `/` is a
    valid unqualified name, `ns//` qualifies `/`, and `/foo`, `foo/`, `//`, and
    `a/b/c` are `read` errors. See
    `docs/20261218-namespaced-symbols-and-keywords/`.
  - *Superseded text (retained for the record):* an earlier draft said "a single
    `/` or `.` separator is allowed: `a/b` ⇒ `(a 'b)`, `a.b` ⇒ `(cons a 'b)`;
    multiple/mixed separators or an empty right side ⇒ `read` error". That was
    carried over from the C reader by mistake. `PLAN.md` §4 specifies
    `namespace/name` qualification and defers `foo.bar`, and the C
    `(cons a 'b)` member-call evaluation rule is not part of v2.
- **Keyword:** `:name`, `:ns/name` (literal, qualified). **Proposed change:**
  `::name` resolves to the current namespace and `::alias/name` through an
  alias (Clojure-style). **OPEN 1.**
- **Number:** per D4.
- **Char (new in v2):** `#\x` for a single scalar; named
  `#\newline #\space #\tab #\return #\backspace #\formfeed #\nul`; and
  `#\u{...}` for arbitrary scalars. **OPEN 2.**
- **String:** `"..."` with escapes `\a \b \f \n \r \t \v \xHH \" \\`; propose
  adding `\u{...}`. Invalid UTF-8 or invalid escapes ⇒ `read` error.
- **Quote sugar:** `'x`, `` `x ``, `,x`, `,@x` (keeps `docs/quote.md`).
- **Deref sugar:** `@x` ⇒ `(deref x)`.
- **Collections:** `( ... )` lists with dotted tail `(a b . c)`, `[ ... ]`
  vectors, `{ k v ... }` maps (even element count required).

`read-string` returns exactly one form; trailing input is an error (confirm).

### Deliberate changes from C

1. Strict delimiters (above).
2. Exponent notation for floats.
3. `UInt` literals.
4. `Char` literals.
5. `::` keyword resolution (if accepted).
6. Opwords removed.
7. No `a/b`/`a.b` reader sugar and no `(cons a 'b)` member-call eval rule;
   qualified names are plain symbols (corrected during P3).

### OPEN

1. Accept `::name` / `::alias/name` resolution? (Recommendation: yes; needed
   for idiomatic `:keys`-style destructuring and namespaced keys.)
2. Accept the `#\...` char syntax, or prefer `\x`? (Recommendation: `#\...`,
   since `\` is otherwise a symbol character.)
3. Defer block comments `#| ... |#` and datum comments `#_ ...`? (Recommendation:
   defer; not in C.)
4. Should `read-string` reject trailing forms? (Recommendation: yes.)

### P3 clarification (recorded during implementation)

These points were not pinned down by D5 and were decided while implementing
P3. They are additive clarifications, not supersessions.

1. **`nil`, `true`, `false` are reader literals.** P3's scope lists nil and
   bool as readable data and D2 requires `repr` to round-trip, which is only
   possible if the reader produces those values. This is a v2 change from C,
   which treats them as symbols resolved in the root environment.
2. **Whole-token number lexing.** A token starting with a digit, or `-`
   followed by a digit, must be a valid number; otherwise it is a `read` error.
   C instead reads a numeric prefix and leaves the remainder as a new token.
3. **`read-string` on empty input is a `read` error** (`unexpected end of
   input`), rather than C's `nil`.
4. **`\xHH` denotes U+00HH**, keeping strings valid UTF-8, rather than C's raw
   byte.
5. **Dotted lists are strict:** at most one tail form, which must be last.
6. **Map `repr` order is insertion order** for the P2 placeholder `Vec` map;
   the D2 "deterministic key order" (sorted) requirement is completed when P8
   introduces the real hash table.
7. **Default `ReadContext.current_namespace` is `user`** (the REPL namespace)
   until P5 introduces real namespaces.
8. **Symbols are taken verbatim; the C `/` and `.` sugar was removed.** This
   corrects the D5 Symbol bullet above at the reviewer's direction. `a/b` is a
   namespace-qualified symbol, `a/b/c` is a plain symbol (protocol-method
   qualification, D7), and `foo.bar` is a plain symbol because member syntax is
   deferred. There is no `(cons a 'b)` member-call evaluation rule in v2.
   *Superseded (20261218):* `a/b/c` is now a `read` error; the
   `namespace/protocol/method` three-component form is deferred, not
   implemented (see the 20261218 milestone).

---

## D6. Core form inventory (special forms vs. macros)

**Status:** accepted
**Blocks:** §18 steps 5–7 (compiler must know which forms it owns) and the
shape of the core library.
**Related:** `modules/langsam.l` (1451 lines of C-era surface to replace).

### Compiler-owned special forms (v1)

`quote`, `quasiquote` (with `unquote`/`unquote-splicing` interpreted only inside
it), `if`, `do`, `let`, `while`, `def`, `fn`, `defmacro`, `set!`, `try`, `ns`.

`defn`/`defn-` are **macros** over `def` + `fn` in v2 (they are special forms in
C). `swap!`/`inc!`/`dec!` are **macros** over `set!`/`deref`. `throw`, `eval`,
`require`, `gc`, `read-string` are **native functions**, not special forms.

> *Superseded (20261218):* the `swap!`/`inc!`/`dec!` family now mirrors
> `set!`/`set-ref!`. The bare forms infer the location from the target (a symbol
> rebinds the binding, anything else is a `Reference`) and
> `swap-ref!`/`inc-ref!`/`dec-ref!` force reference semantics. See
> `docs/20261218-inc-dec-ref/`.

### Core native functions (Rust, always present)

- Arithmetic/comparison: `+ - * / mod`, `= not= < <= > >=`, `cmp`, `eq`.
- Cons/list: `cons`, `car`, `cdr`, `list`, `reverse`. (`setcar`/`setcdr`
  removed — lists are immutable in v2.)
- Collections: `vector`, `map`, `buffer`, `get`, `contains?`, `put!`, `del!`,
  `len`, `slice`, `copy`, `deepcopy`.
- Iteration/mutation: `iter`, `next`, `deref`, `set!`-support.
- Calls/types: `apply`, `type`, `isa?`.
- Runtime: `throw`, `eval`, `read-string`, `repr`, `str`, `format`, `name`,
  `symbol`, `keyword`, `gensym`, `macroexpand-1`, `macroexpand`, `gc`,
  `require`.
  - *Superseded (20261218):* the generic `name` native (and the `namespace`
    native added later) are replaced by six type-specific accessors:
    `symbol-name`, `symbol-namespace`, `symbol-parts`, `keyword-name`,
    `keyword-namespace`, and `keyword-parts`. See
    `docs/20261218-drop-namespace-and-name/`.

### Core library (Langsam source)

- Predicates and helpers: `nil? some? not boolean? integer? uint? float?
  string? char? symbol? keyword? cons? vector? map? buffer? function? type?
  number?`, `identity`, `not=`, `min`, `max`.
- Control/convenience macros: `and or when unless cond case if-let if-match
  when-let when-match while-let while-match cond-let cond-match -> ->> as->
  doto`.
- Definitions: `defn defn- def- declare`.
- Collections: `count map filter reduce for range each some every concat
  reverse sort keys vals`.
- Facilities: `defprotocol extend-type defrecord deftype defmulti defmethod`,
  `derive isa?` (hierarchy), and schemas.

The frozen list, with signatures and docstrings, goes in `CORE.md` before the
relevant phases. `PLAN.md` §3 governs what is excluded (PEG, XML, assembler,
streams, OS, persistent collections, prototype inheritance, opwords).

### OPEN

1. Confirm `defn` becomes a macro (not a special form). (Recommendation: yes.)
2. Confirm `ns` is a special form while `require` is a native function.
3. Any core names you want to fix now (e.g. `mod` vs `%`, `len` vs `count`)?

### P12 clarification (recorded during implementation)

`return` is added as a compiler-owned special form, `(return value?)` (P12's
`finally`-on-early-return criterion requires it). It evaluates its value into a
per-function return slot, runs every enclosing `finally` (innermost first), and
returns. This extends the D6 special-form list; it does not change any form
listed there.

---

## D7. Namespaces and symbol resolution

**Status:** accepted
**Blocks:** §18 step 13 (and step 5 for qualified symbols).
**Related:** `PLAN.md` §14, D6.

### Objects

- **`Namespace`:** name (`Symbol`), `vars` (`name → Var`), `aliases`
  (`alias → Namespace`), `refers` (`name → Var`), metadata, version.
- **`Var`:** namespace, name, root value, metadata (doc, private?, macro?,
  arglists), source location. A stable binding cell; referring a name aliases
  the same `Var`, never copies its value.

### Compile-time symbol resolution order

1. Lexical local (register).
2. Qualified `ns/name`: resolve `ns` as an alias or a full namespace name, then
   find the `Var`.
3. Protocol-qualified `ns/protocol/method`: resolve the protocol method
   (`PLAN.md` §4).
   - *Superseded (20261218):* the three-component protocol-qualified form is
     not implemented; protocol dispatch remains explicit. Symbols now carry
     structured components and `a/b/c` is a `read` error.
4. `refers` entry.
5. `Var` defined in the current namespace.
6. Core/builtin name (core namespace `Var`).
7. Otherwise a `syntax`/unbound-symbol error.

Other slash counts are rejected initially (`PLAN.md` §4).

### Keywords

`:ns/name` is a literal qualified keyword (no resolution). If D5 OPEN 1 is
accepted, `::name`/`::alias/name` resolve at read/compile time.

### `ns` and `require`

- `(ns app (:require [collections :as c] [collections :refer [Iterable/iter]]
  [other :refer [x] :rename {x y}]))` creates/switches the current namespace and
  installs aliases and refers.
- `require` is a Rust-backed core operation: resolve an embedded module by name,
  consult/populate the module cache, create the namespace, compile the module
  source into it, reject cyclic `require` chains, and return the namespace.
- Explicit `alias`, `refer`, and `in-ns` functions are available for
  programmatic use.

### Visibility

Conventional, not enforced: names beginning with `-` are private (keeps the C
stdlib convention). `:private` metadata may be honored by tooling.

### Open

1. Confirm `-` prefix as the private convention.
2. Confirm unbound-Var reference is a `syntax` error rather than `nil`.
3. Confirm cyclic `require` is an error (not a partial load).

### P5 clarification (recorded during implementation)

1. **`def`/`defn` create the Var at compile time.** This lets a function
   reference itself by name (recursion) before the `def` executes. The runtime
   `SETVAR` sets the Var's root; an unexecuted `def` leaves the root `nil`.
2. **`ns` is a compile-time directive.** It creates/switches the namespace used
   for subsequent forms and updates the VM's current namespace, so it also works
   across REPL inputs. `:require`/`:refer`/`:rename` clauses are deferred to P13.
3. **`defn`/`defn-` use a minimal hand-rolled expander** (not real macros); P7
   replaces this with the macro system. An optional docstring after the name is
   recorded on the Var; `defn-` marks it private.
4. **`let` bindings are symbols only in P5** (patterns are P6/P11). `let` emits
   `CLOSE` at scope exit so captured bindings are closed before their registers
   are reused.
5. **Namespaces are GC roots.** The namespace registry and the current namespace
   are marked during collection.
6. **No `set!` in P5.** Var roots are mutated only by `def`; local/upvalue
   mutation arrives in P8, though the open/closed upvalue machinery is already
   in place.
7. **`langsam.core` is empty in P5.** Arithmetic/comparison remain compiler
   intrinsics; core natives move there in later phases.

---

## D8. Protocols, types, and generic dispatch

**Status:** accepted
**Blocks:** P9 (protocols and dispatch caches) and P10 (type descriptors and
records).
**Related:** `PLAN.md` §6–§7, D2 (value/object model), D6 (core names).

### Decision

#### Object model

Three heap objects carry the machinery:

```rust
Object::Type {
    name: Box<str>,
    id: u32,                 // stable built-in id; user types get fresh ids
    parent: Option<ObjId>,   // single inheritance (P10)
    fields: Vec<Box<str>>,   // fixed record slots (P10)
}
Object::Protocol {
    name: Box<str>,
    methods: Vec<Box<str>>,  // method names, in declaration order
}
Object::Method {
    protocol: ObjId,         // the owning Protocol
    name: Box<str>,          // the method name
}
```

`Method` is invokable: `(m recv args...)` dispatches. `Type` and `Protocol` are
ordinary (non-invokable in P9; `Type/new` conversion is P10).

#### Types

Every value has a type descriptor returned by `Vm::type_of`:

- immediates map to the built-in `Nil`, `Boolean`, `Int`, `UInt`, `Float`,
  `Char`;
- heap objects map by object kind (`String`, `Symbol`, `Keyword`, `Cons`,
  `Vector`, `VectorSlice`, `StringSlice`, `Map`, `Buffer`, `Function`,
  `Native`, `Reference`, `Iterator`, `Type`, `Protocol`, `Namespace`, `Var`,
  `Exception`);
- records (P10) report their own descriptor.

Built-in descriptors are created at VM init and bound to Vars in `langsam.core`
under their capitalized names (`Vector`, `Map`, `Int`, ...). The existing
symbol-based `isa?` used by type-head patterns is retained; a new `isa?` native
compares descriptors by identity (and, in P10, walks the single-parent chain).

#### Protocols and implementations

- `defprotocol` defines a `Protocol` and, for each method, a Var in the current
  namespace holding a `Method` object. Method clauses are
  `(name [params...] body...)`; a body is the **default implementation**.
- `extend-type` registers implementations for `(protocol, type)` pairs.
- Both are **native macros over primitives**:
  - `extend*` — `(extend* type protocol 'method fn)` stores one implementation,
    bumps the generation, and returns `nil`;
  - `register-default` — `(register-default protocol 'method fn)` stores a
    default.
- Dispatch of `(m recv args...)`:
  1. resolve the implementation for `(protocol, type_of(recv), m)` from the
     extension table;
  2. otherwise use the protocol's default for `m`;
  3. otherwise raise a `protocol` error naming the protocol, method, and type.
  The implementation is called with `(recv args...)` (the receiver is the first
  parameter).

#### Dispatch caches and generations

The VM keeps `extensions: HashMap<(protocol, type), {method -> impl}>`, a
monotonic `generation: u64`, and a `method_cache` keyed by
`(protocol, type, method)`. Any `extend*`/`register-default` bumps the
generation and clears the cache, so redefining an implementation takes effect
immediately without a restart.

#### Built-in protocols (finalized names)

Created in `langsam.core`; each method name is also the name of the native that
dispatches through it.

| Protocol | Methods | Built-in operation(s) |
|---|---|---|
| `Equatable` | `equal` | `=`, `not=` |
| `Comparable` | `cmp` | `<`, `<=`, `>`, `>=` |
| `Arithmetic` | `add`, `sub`, `mul`, `div`, `mod`, `neg` | `+`, `-`, `*`, `/`, `mod` |
| `Indexable` | `get`, `put`, `del`, `contains` | `get`, `put!`, `del!`, `contains?` |
| `Sized` | `len` | `len` |
| `Iterable` | `iter` | `iter` |
| `Iterator` | `deref`, `next` | `deref`, `next` |
| `Invokable` | `invoke` | calling a value |
| `Showable` † | `repr`, `str` | `repr`, `str` |
| `Sliceable` | `slice` | `slice` |

> **Superseded (20261218):** `Showable` originally also carried a `name`
> method dispatching the generic `name` native. It became `repr`/`str` only in
> the namespaced-symbols milestone, and the generic accessor was later replaced
> by the six type-specific symbol/keyword accessors. The `†` marks the removed
> `name` entry.

Built-in types use the Rust fast path; **built-in types are closed to
built-in-protocol overrides**. The extension table is consulted only for
non-built-in types (P10 records) and for operand types the fast path does not
handle, so a user type can implement `Arithmetic`, `Indexable`, `Showable`,
etc. while built-in behavior stays canonical and fast. Extending a built-in
*type* to a *new* protocol still works — that is ordinary method dispatch, not
operation dispatch.

> **Revised during P9** (see the P9 clarifications): the first draft consulted
the extension table *before* the fast path, allowing built-in types to be
overridden. That produced two parallel semantics (e.g. `=` honouring an
`Equatable` override while map keys did not, and `get` diverging from
iteration), broke invariants, and cost a lookup on every hot-path operation.
Built-in types are now closed.

#### Extensibility of `PLAN.md` §7's operation list

| Operation | Extensible | Mechanism |
|---|---|---|
| truthiness | no (documented) | baked into the VM (`nil`/`false` only) |
| hashing | no (documented) | map keys are restricted to immutable built-ins |
| equality / comparison | yes | `Equatable` / `Comparable` |
| arithmetic | yes | `Arithmetic` |
| conversion / cast | deferred to P10 | `Type/new` |
| indexing / associative access | yes | `Indexable` |
| mutation | yes | `Indexable` (`put`/`del`) and `set-ref` |
| length | yes | `Sized` |
| iteration | yes | `Iterable` / `Iterator` |
| dereferencing | yes | `Iterator` |
| invocation | yes | `Invokable` |
| repr / str / name | yes | `Showable` |
| slicing | yes | `Sliceable` |

GC marking/freeing and compilation/evaluation internals are not protocols
(`PLAN.md` §7).

### Rationale

A small number of named protocols keeps the built-in surface discoverable and
lets P10 records reuse the same extension table and cache. Representing methods
as `Method` objects (rather than special Vars) means ordinary name resolution
and first-class use work unchanged.

### Alternatives considered

- One giant `LangsamT`-style operation table: rejected — it hides the
  user-facing protocol names and makes partial extension awkward.
- Storing implementations on the `Type` descriptor: rejected for P9 — a
  `(protocol, type)` table handles user protocols defined after the type and
  makes generation-based invalidation straightforward.

### OPEN

1. Confirm the built-in protocol/method names above (the P9 handoff note
   requires them to be finalized). (Recommendation: accept as listed.)
2. Should built-in operations consult the extension table before the fast path
   (allowing overrides of built-in types), or only as a fallback for
   non-built-in types? (Recommendation: before — maximum extensibility, at the
   cost of one hash lookup per operation.)

### Resolutions (P9)

1. **Built-in protocol/method names accepted as listed.** They are installed
   in `langsam.core` at VM init.
2. **Fast path first; built-in types closed to operation overrides.** A
   built-in operation uses the Rust fast path for built-in types and consults
   the protocol extension table only for non-built-in types (P10 records) and
   operand types the fast path does not handle. `extension_for` early-returns
   while the extension table is empty, so the common case costs one `is_empty`
   check. This supersedes the earlier "extension table consulted first"
   resolution, which allowed overriding built-in types (see the revision note
   above and the P9 clarifications).

---

## D9. Pattern compilation strategy

**Status:** accepted
**Blocks:** P6 (basic patterns) and P11 (full pattern compiler).
**Related:** `PLAN.md` §10, `docs/bind.md`, D1 (bytecode), D6 (special forms),
D7 (binding scopes).

### Decision

1. **Patterns are ordinary data.** A pattern is a reader value, not a separate
   AST: a symbol binds; a non-symbol atom (`nil`, `Boolean`, number, `Char`,
   `String`, `Keyword`) is a literal match with `=`; a vector is a sequence
   pattern; a list is a type-head or special pattern; a map is a map pattern
   (P11). `_` is an ordinary symbol in P6, not a wildcard.
2. **Patterns compile to register bytecode with an explicit failure target.**
   The pattern compiler takes a pattern, the register holding the value, and a
   set of failure jumps; it emits instructions that bind the pattern's variables
   into fresh registers and jump to the failure target on mismatch. No
   environment map is allocated.
3. **Simple patterns are direct.** A symbol binds with no copy when the value
   register is already stable (function parameters, `let` bindings); a nested
   symbol copies into a fresh binding register. A literal emits
   `EQ tmp, value, literal` then `JMPIFNOT tmp, fail`. A type-head
   `(Type pat)` emits `ISA tmp, value, Type` then `JMPIFNOT tmp, fail`, then
   compiles `pat`.
4. **Sequence primitives.** New opcodes:
   - `LEN A, B` — `R[A]` = length of `R[B]` as `Int` for `nil`/cons/vector,
     otherwise `-1`;
   - `ELEM A, B, C` — `R[A]` = 0-based element `R[C]` of `R[B]` (`nil` when out
     of range or not a sequence);
   - `REST A, B, C` — `R[A]` = a proper list of the elements of `R[B]` from
     index `R[C]`.
   These are also the basis for the P8 collection operations.
5. **Vector patterns.** `[p0 p1 ...]` computes `LEN` and fails when it is less
   than the number of required positions (this also rejects non-sequences,
   since `-1 < n`). Each required position binds via `ELEM` and recurses.
   `& rest` binds `REST` from the required count. `&opt` entries are handled
   with a per-entry conditional described in point 8. Extra elements are ignored
   unless captured with `&`.
6. **Failure handling.**
   - `let`, function parameters, and (future) `def` patterns compile their
     failure jumps to a `BIND_FAIL` opcode that aborts evaluation with a `bind`
     error. Real exceptions and unwinding land in P12.
   - `if-match` compiles failure jumps to its else branch.
   - `if-let` is truthiness-guarded: a falsey rhs runs else; a truthy rhs binds
     the pattern, and a binding failure aborts.
7. **`if-let` and `if-match` are compiler-recognized forms in P6** (like
   `defn`); P7/P11 may reimplement them as macros over the same compiler
   support.
8. **`&opt` defaults evaluate in the binding scope.** For an optional at index
   `i`, the compiler emits: if `LEN < i+1`, evaluate the default into the
   element register and set the presence flag to `false`; otherwise bind `ELEM`
   and set the flag to `true`; then compile the optional pattern against the
   element register. Earlier bindings are already in registers, so defaults can
   reference them.
9. **`isa?` is a stub in P6.** `ISA` matches when the head is a symbol equal to
   the value's diagnostic type name (`Int`, `UInt`, `Float`, `Char`, `String`,
   `Boolean`, `Nil`, `Symbol`, `Keyword`, `Cons`, `Vector`, `Map`, `Buffer`,
   `Function`, `Var`, `Namespace`). Type descriptors and classes extend this in
   P9/P10.
10. **Pattern temporaries are not individually freed in P6.** The pattern
    compiler allocates scratch and binding registers and leaves them live until
    the enclosing scope ends; register pressure is low enough at this stage.
    P11 may add a dedicated scratch pool.
11. **Structural `=` is extended to strings now** so that string literal
    patterns match by content; lists/vectors/maps are completed in P8.

### Out of scope for P6

Map and `:keys` destructuring, `cons`/`and`/`or`/`pred`/`guard` patterns,
quasiquoted patterns, and catch-clause patterns are P11/P12. `def` accepts only
a symbol name until P11.

> **Superseded in part by P7.** The original note deferred *both* `&` and `&opt`
> parameters to P11. P7 promotes `&` **rest parameters** (a variadic arity range
> plus argument packing in the VM) so user macros can take `[x & body]`;
> `&opt` parameters remain P11. `&`/`&opt` *inside* a parameter's vector pattern
> have worked since P6.

### OPEN

1. Should `_` be a wildcard rather than a binding? (Recommendation: no for P6;
   revisit in P11.)
2. Should `let`/`fn` patterns that fail raise a `bind` error or a `syntax`
   error? (`docs/bind.md` says `bind`.) Confirm.

### Resolutions (P11)

1. **`_` is an ordinary symbol**, not a wildcard. It binds like any other
   symbol; a user who wants to ignore a value can still name it. Revisit only
   if wildcard semantics are wanted.
2. **Failures raise `bind`; invalid pattern syntax raises `syntax`.** This
   matches `docs/bind.md` and the implementation.

---

## D10. Module embedding/registration and the CLI/REPL contract

**Status:** accepted
**Blocks:** P13 (`require`, embedded modules, the CLI/REPL).
**Related:** `PLAN.md` §14/§17, D7 (`ns`/`require`/namespaces), D6 (core
library inventory), the C `docs/import.md` loader.

### Decision

**Rust-owned module registry.** The VM owns three module structures:

- `embedded: HashMap<Box<str>, &'static str>` — module name → source, populated
  with `include_str!` constants;
- `module_cache: HashMap<Box<str>, ObjId>` — loaded module name → namespace;
- `loading: Vec<Box<str>>` — the in-progress `require` stack.

Public Rust API:

- `Vm::register_module(&mut self, name: &str, source: &'static str)`;
- `Vm::require(&mut self, name: &str) -> Result<ObjId>`;
- `Vm::load_core(&mut self) -> Result<()>` (idempotent).

Sources live in `src/core.l` (the core library) and, from P14, `src/modules/`.
They are embedded with `include_str!`; there is no runtime filesystem lookup,
no `dlsym`, and no precompiled-bytecode module format.

**`require` semantics.**

1. Cache hit → return the cached namespace (criterion 1).
2. Name already on the `loading` stack → raise kind `require` with the cycle
   path, e.g. `cyclic require: a -> b -> a` (criterion 2). No partial load.
3. Name not registered → raise kind `require`, `module not found: <name>`.
4. Otherwise: `ensure_namespace(name)`, push the name, save/restore
   `current_namespace`, compile and execute the source in that namespace, pop,
   cache, and return the namespace. A load error propagates and the namespace
   is **not** cached.

**`ns` `:require` clauses** (compile-time, per the D7/P5 clarification):

```lisp
(ns app
  (:require [collections :as c]
            [collections :refer [iter count]]
            [other :rename {x y}]))
```

- A clause is `(:require spec...)`; each spec is a bare `module` symbol or a
  vector `[module option*]`.
- Options: `:as alias`, `:refer [name...]`, `:rename {old new ...}`.
- Each spec calls `require`; the results install an alias (`alias_namespace`),
  refers (`refer_var`), and renamed refers on the `ns` namespace. A `name`
  containing `/` is resolved as an explicit `module/name` refer.
- Malformed clauses raise `syntax`.

**Programmatic namespace operations (native functions):** `(in-ns name)`
(create/switch, returns the namespace), `(alias alias target)`, and
`(refer target name...)`. These mirror the `ns` clause effects for use at
runtime.

**Core library.** `src/core.l` is registered as `langsam.core` and loaded into
the pre-existing core namespace at VM startup (`Vm::with_config` calls
`load_core` after the natives). Its contents follow D6's core-library list;
P14 adds the library modules for multimethods/hierarchies and schemas.

**Reader incompleteness.** An unterminated form is reported as a distinct
`Error::Incomplete` so the REPL can buffer more input instead of treating it as
a hard read error.

**CLI/REPL contract.**

| Invocation | Behavior |
|---|---|
| no arguments | REPL: buffer lines until the accumulated source is complete, evaluate, print `repr` of each result; report errors to stderr and continue (never abort the loop). |
| `-e EXPR` | Evaluate `EXPR`, print `repr` of the result; exit 0, or 1 on an uncaught exception. |
| `SCRIPT` | Read the file from the host filesystem and execute it; exit 0, or 1 on an uncaught exception. Langsam itself has no filesystem API. |
| `--dump-bytecode` | Compile without executing and print the disassembly. |
| `-h`/`--help`, `-V`/`--version` | As today. |

The core library is loaded at startup, so `-e`, scripts, and the REPL all see
the P5–P12 surface (criterion 6).

### Rationale

- `PLAN.md` §14 makes module loading a Rust concern; a static registry keeps it
  out of the language and avoids platform-specific dynamic lookup.
- `include_str!` bakes modules into the binary, so tests and the CLI load them
  with no filesystem dependency and no search path.
- Doing `require` at compile time in `ns` is required: aliases and refers must
  be visible to the compiler for the forms that follow.
- Distinguishing incomplete reads lets the REPL support multi-line forms
  without guessing from error strings.

### Alternatives considered

- **C's `dlsym`-based loader** (`langsam_module_<name>_{size,data,load}`):
  rejected — needs `-rdynamic`/`-ldl`, is not portable, and the plan calls for
  Rust-owned resolution.
- **C's insert-first cycle handling**: rejected — D7 requires cyclic `require`
  to be an error, not a partial load.
- **Handling `ns` clauses at runtime**: rejected — later forms in the same unit
  would not see the aliases/refers.
- **Lazy core loading**: rejected — the plan says the core library is loaded at
  startup; eager loading also surfaces core-source bugs immediately.

### OPEN

1. Confirm `require` uses kind `require` for both missing and cyclic modules.
2. Should `ns` accept only `:require`, or also `:import`/`:use` aliases?
   (Recommendation: `:require` only.)
3. REPL polish: should `nil` results be printed, and should there be a prompt
   (`langsam> `)? (Recommendation: print all results; keep the prompt.)

### Resolutions (review)

1. **`require` uses kind `require`** for both missing and cyclic modules.
2. **`ns` accepts `:require` only** — no `:import`/`:use` aliases.
3. **Print all results (including `nil`) and keep the `langsam> ` prompt.**

---

## P11. Full pattern compiler — clarifications

**Status:** accepted (implementation notes; `D9` covers the strategy).

1. **Direct compilation for simple patterns.** Symbols, literals, vectors
   (`&`/`&opt`), maps (`{pat key}`/`:keys`), `cons`, `and`, `pred`, `guard`,
   type heads, quote, and quasiquote compile to register bytecode with a
   failure-jump list. No runtime pattern interpreter and no environment map.
2. **`or` uses pre-allocated registers.** Every name bound by any branch is
   collected up front and given one register, so the successful branch's
   bindings are visible to the enclosing scope; each non-final branch jumps
   over the remaining branches on success and falls through on failure.
3. **Map presence.** Map patterns guard on `associative?` (a bind failure
   otherwise); `:keys` uses `key-present?` — exact map presence, else a non-nil
   `get`.
4. **`&opt`/`&` parameters pack the arguments** into a list at `R[0]` and bind
   the parameter vector as a pattern; the arity is
   `required..=required+optional` (or `>= required` with `&`). Functions with
   only required parameters keep the direct register binding (criterion 5).
5. **Type heads** accept a type descriptor, a symbol naming one, or a bare type
   name; `isa?` walks the (P10) parent chain.
6. **`def` accepts patterns**: the pattern binds into temporaries, then each
   bound name is defined as a Var in the current namespace.
7. **`catch` clause patterns** are supported by the shared binder; the `try`
   form itself arrives in P12.
8. **Stdlib wrappers** `when-let`, `while-let`, `when-match`, `while-match`,
   `cond-let`, and `cond-match` are native macros over `if-let`/`if-match`/
   `while`.

---

## P7. Macros and expansion tooling — clarifications

**Status:** accepted (implementation notes; no new numbered decision was
required before P7).

1. **`defn`/`defn-` are native macros.** Per D6 they are macros over `def` +
   `fn`; P7 replaces the P5 hand-rolled compiler form with a native macro that
   emits `(def name (fn ...))` and records the optional docstring and (for
   `defn-`) the private convention on the Var at expansion time. The
   `langsam.core` Vars for `defn`/`defn-` are marked as macros.
2. **Natives are Rust `fn` pointers.** `Object::Native` carries a
   `fn(&mut Vm, &[Value]) -> Result<Value>`. Natives receive evaluated
   arguments and are dispatched from `CALL`/`TAILCALL` and from
   `Vm::call_value`. They must register any values that could be collected; no
   collection currently happens during a native.
3. **Macros are invoked at compile time.** The compiler resolves a list head to
   a macro Var, calls it with the unevaluated argument forms via
   `Vm::call_value`, and recursively compiles the expansion. Macro functions
   cannot capture enclosing locals (`syntax` error). A macro that keeps
   expanding is stopped after 200 levels with a `syntax` error (D6's
   "clear error rather than infinite recursion").
4. **Expansion happens before special-form dispatch and before pattern
   binding.** Patterns are data and are not macro-expanded; a macro used as a
   binding value expands when that value is compiled.
5. **`quasiquote` is compiler-owned.** It builds lists/vectors/maps with the new
   `CONS`/`APPEND`/`TOVECTOR` opcodes (37–39), supports `unquote` and
   `unquote-splicing` at depth 1, and preserves nested quasiquotes.
6. **`&` rest parameters are a P7 addition.** `FunctionProto` gains a
   `variadic` flag; a variadic callee requires `B >= arity` and the VM packs the
   extra arguments into a list at `R[arity]`. `&opt` parameters remain P11 (see
   the D9 note above).
7. **Bug fix.** `(if c t)` with no else previously fell through and overwrote the
   then value with `nil`; the compiler now emits a jump over the else. This was
   latent since P4 and is fixed in P7.

---

## P8. Collections, mutation, references, copying, iteration — clarifications

**Status:** accepted (implementation notes).

1. **Maps are insertion-ordered with linear lookup.** `Object::Map` stays a
   `Vec<(Value, Value)>`; `get`/`put!`/`del!`/`contains?` scan with structural
   `=`. Keys must be immutable/hash-stable (numbers, chars, booleans, `nil`,
   strings, symbols, keywords, lists); vectors, maps, buffers, slices, and
   references are rejected with a `key` error at construction (`NEWMAP`) and at
   `put!`. A hash index can be added later without changing semantics.
2. **New object kinds.** `Object::Reference { collection, key }` (a mutable slot
   into a map or vector), `Object::VectorSlice { base, start, end }`,
   `Object::StringSlice { base, start, end }`, and `Object::Iterator { items,
   index, consumed }`.
3. **`=` is structural** for strings, buffers, lists, vectors, and maps
   (order-independent), identity for other heap values. It carries a
   currently-compared pair set and raises `cycle` rather than recursing;
   comparing a value with itself short-circuits to `true`.
4. **`set!` semantics.** `(set! sym value)` rebinds a local/upvalue/Var;
   `(set! expr value)` evaluates `expr` to a `Reference` and writes through it.
   `gep` returns a `Reference` (or `nil` when missing). `swap!` evaluates its
   target once to a reference, reads it with `deref`, applies the function, and
   writes the result back via `set-ref`.
   - *Superseded (20261218):* `set!` is binding-only. A non-symbol target is a
     `syntax` error; write through a `Reference` with `set-ref!`.
5. **`swap!`/`inc!`/`dec!` are native macros** over the internal `set-ref` and
   `deref` natives (D6), not special forms. They operate on references; use
   `set!` to rebind a plain binding.
   - *Superseded (20261218):* the `!` forms and the `-ref!` forms are strictly
     separate. `set!`/`swap!`/`inc!`/`dec!` rebind a binding (symbol target);
     `set-ref!`/`swap-ref!`/`inc-ref!`/`dec-ref!` write through a `Reference`.
     There is no automatic fallback. See `docs/20261218-inc-dec-ref/`.
6. **Arithmetic and comparison are also first-class core natives** (`+ - * /
   mod = not= < <= > >= not`), registered in `langsam.core`, so `apply` and
   higher-order use work; the compiler still emits specialized opcodes when they
   appear in operator position (D1/D6).
7. **`slice` shares storage.** A `VectorSlice` reads and writes through its
   base (writes are visible both ways, and slicing a slice keeps the base); a
   `StringSlice` is a read-only codepoint view that `str` materializes. Negative
   indices count from the end; out-of-range slice bounds raise `slice`.
8. **`copy` is shallow; `deepcopy` is deep** and rejects cycles with a `copy`
   error. `copy` rebuilds a list spine and copies vector/map/buffer storage.
9. **Iterators are snapshots.** `(iter coll)` materializes the elements and
   returns `nil` for an empty collection; `deref`/`next` on a consumed iterator
   raise (`deref`/`next`), and `next` at the end returns `nil`. Strings yield
   codepoints, buffers yield byte `Int`s, maps yield `[key value]` vectors.
10. **Invokable values.** Maps, vectors, vector slices, and keywords are
    callable through `get`. Types as invokables remain P10.
11. **`format`** supports `%s` (string form), `%r` (repr), and `%%`.

---

## P9. Protocols and dispatch caches — clarifications

**Status:** accepted (implementation notes; resolves D8's OPEN items).

1. **Object kinds.** `Object::Type { name, id, parent, fields }`,
   `Object::Protocol { name, methods }`, and `Object::Method { protocol, name }`
   (P9 uses `name`/`id`; `parent`/`fields` are filled in P10). `Method` is
   invokable and dispatches.
2. **Built-in type descriptors** are created at init for every value kind and
   bound to capitalized Vars in `langsam.core`. `Vm::type_of` maps a value to
   its descriptor; `isa?` walks the (P10) parent chain by identity.
3. **`defprotocol`/`extend-type` are native macros** over `extend*` and
   `register-default`. `defprotocol` creates the protocol and its method Vars at
   expansion time (so later forms resolve them) and returns a `do` form
   registering any defaults at run time.
4. **Dispatch order:** extension table, then protocol default, then a
   `protocol` error. Implementations receive the receiver as the first
   parameter. The resolved implementation is memoized in `method_cache` keyed by
   `(protocol, type, method)`.
5. **Generations.** `extend*`/`register-default` bump `generation` and clear
   `method_cache`, so redefinition takes effect without a restart.
6. **Built-in operations dispatch through protocols for user types.** The
   native operations (`get`/`put!`/`del!`/`contains?`, `len`, `iter`/`next`/
   `deref`, `repr`/`str`/`name`, `slice`) and the compiler's specialized
   `+ - * / mod`, comparisons, and `=` use the Rust fast path for built-in
   types and consult the extension table only for non-built-in types (P10
   records) and operand types the fast path does not handle. Built-in types are
   therefore closed to built-in-protocol overrides; extending a built-in type
   to a *new* protocol still works via method dispatch.
   *(Revised during P9: the first implementation consulted the extension table
   before the fast path, which allowed overriding built-in types and produced
   two parallel semantics; see the D8 revision note.)*
7. **Non-extensible (documented):** truthiness (`nil`/`false` only) and map-key
   hashing/policy (keys restricted to immutable built-ins). Conversion/`cast` is
   deferred to P10 (`Type/new`).
8. **`Showable` overrides** apply to the `repr`/`str`/`name` natives; internal
   diagnostic `repr` used in error messages is unchanged.
   *(Superseded (20261218): `Showable` carries only `repr`/`str`, and the
   generic `name`/`namespace` natives are replaced by the six type-specific
   symbol/keyword accessors.)*

---

## P10. Type descriptors and records — clarifications

**Status:** accepted (implementation notes; `D8` covers the API).

1. **Module organization.** The P9 protocol machinery now lives in
   `src/protocols.rs` (the P9 deliverable, completed here) and the P9/P10 type
   and record machinery in `src/types.rs` (the P10 deliverable). `Vm`'s fields
   used across modules are `pub(crate)`; `impl Vm` blocks live in each module.
2. **`Object::Type`** is `{ name, id, parent, fields, meta, builtin }`. The
   `fields` list is the full ordered list (parent fields then own). `meta` is a
   user value (a map or `nil`).
3. **`deftype`** is a native macro: `(deftype Name [fields...])` or
   `(deftype Name Parent [fields...])`. It computes the field list (rejecting
   duplicates), requires the parent to be a user-defined type, creates the
   descriptor at expansion time, binds the Var, and bumps the generation.
   Hierarchy cycles and multiple parents are structurally impossible (fresh
   descriptors, single-parent syntax).
4. **Records.** `Object::Record { descriptor, fields }`; `type_of` returns the
   descriptor. `get`/`contains?`/`len` use the field list; `put!` on an unknown
   field raises (fixed slots); records compare structurally (same descriptor and
   equal fields) with cycle detection. `repr` is `#<Type :field value ...>`.
5. **Type invocation (`Type/new`).** Invoking a descriptor takes exactly one
   argument: user descriptors construct records (from a map-like value or an
   exact-descriptor instance), built-ins convert scalars/sequentials
   (`Int`/`UInt`/`Float`/`Char`/`Boolean`/`String`/`Vector`/`Buffer`/`Symbol`/
   `Keyword`). Unsupported conversions raise `cast` or `type`.
6. **Metadata.** `set-type-meta!` / `type-meta` read and write `meta`;
   `set-type-meta!` bumps the generation and clears the dispatch cache, as does
   `extend*`/`register-default` and `deftype`.
7. **Out of scope (P14):** schema validation.

---

## P12. Exceptions, unwinding, `eval` — clarifications

**Status:** accepted (implementation notes; `D3` covers the model).

1. **`Error::Thrown(Value)`** carries an in-flight payload. `Error` no longer
   derives `PartialEq`/`Eq` (a `Value` is not comparable); tests use `.kind()`.
2. **Exception table.** Each `FunctionProto` has `handlers: Vec<Handler>` with
   `{ start, end, target, register }`. `find_handler` picks the innermost
   covering range (largest `start`, then smallest `end`), which matters because
   nested `try` bodies can share a `start`.
3. **Run loop split.** `run` sets up the entry frame and dispatches uncaught
   errors; `run_frame` executes instructions and keeps `Frame.pc` current.
   `dispatch_exception(err, floor)` unwinds to `floor`, closing upvalues, and
   deposits the payload. Rust errors become `(kind . message)` payloads;
   `Error::Thrown` payloads pass through. Re-entrant `run` (from `eval` or a
   macro) stops at its own floor, so exceptions propagate as values to the
   caller's dispatcher.
4. **`finally` lowering.** A try reserves `result`, `pending` (0 normal, 1
   return, 2 throw), and `payload` registers. The body range points at the catch
   dispatch (or a throw stub); each catch body range points at the throw stub;
   the shared `finally` block is entered from every path and its epilogue
   dispatches on `pending`. The epilogue's return case jumps to the enclosing
   finally or `RETURN`s the reserved return slot; its throw case jumps back to a
   rethrow site placed outside this try's ranges (so enclosing handlers still
   see it). `return` sets `pending = 1` on every active finally and jumps to the
   innermost. No `THROW` opcode: rethrow re-invokes the `throw` native.
5. **Tail calls inside `try`.** Body, catch, and finally forms are compiled
   without `TAILCALL`, because the pending-action epilogue must still run.
6. **`eval`.** `Vm::eval_form` swaps `current_namespace`, runs the normal
   read/expand/compile/execute path, and restores it. Lexical locals are not
   visible. `(eval form ns)` accepts a namespace, symbol, or keyword.
7. **Natives added:** `throw`, `raise`, `ex-kind`, `ex-message`, `eval`, `gc`;
   `assert` is a native macro. `Exception` invocation wraps a payload.
8. **Known edge cases.** A `throw`/`return` in a `finally` overrides the pending
   action; a `finally` entered via `return` that completes normally returns the
   original value; `try` with an empty body yields `nil`.

---

## P13. Modules, `require`, and the CLI — clarifications

**Status:** accepted (implementation notes; `D10` covers the contract).

1. **Registry fields.** `Vm` gained `embedded`, `module_cache`, and `loading`
   (see `D10`); `register_embedded_modules` registers `langsam.core` from
   `src/core.l` and every entry in `embedded::MODULES`.
2. **`require` save/restore.** `require` saves and restores
   `current_namespace` around compiling/executing the module, pushes/pops
   `loading`, and only caches the namespace on success.
3. **`ns` is compile-time.** `compile_ns` switches the namespace and processes
   `:require` specs by calling `require` (loading modules during compilation)
   and installing aliases/refers via the shared `apply_require_options` used by
   the `require` native.
4. **`declare` is a native macro** that creates Vars directly rather than
   expanding to `(def x nil)`: a runtime `def` would clobber a macro installed at
   compile time (this surfaced while bootstrapping `src/core.l`).
5. **`Error::Incomplete`.** EOF inside a form is a distinct error so the REPL
   can buffer more input.
6. **Core library bootstrap order.** `src/core.l` uses only natives, special
   forms, and previously defined macros inside macro bodies (library functions
   are not available at expansion time), and forward-declares functions with
   `declare`. Added natives: `reverse`, `eq`, `cmp`, `read-string`, `symbol`,
   `keyword`, `require`, `in-ns`, `alias`, `refer`.
7. **`map` is the sequence function.** There is no `map` constructor native;
   `{}` literals cover map construction (a small divergence from D6's list).
8. **`for`** is a side-effecting loop macro (returns `nil`), matching the C
   library; `range` returns a list.
9. **Top-level-form evaluation.** `eval_str`, module loading, and the REPL
   compile and execute one top-level form at a time (matching the C
   read-eval-print loop), so a runtime `in-ns`/`alias`/`refer` affects the forms
   that follow. `read_prefix` reads the complete prefix of a buffer so the REPL
   can evaluate finished forms while keeping an incomplete trailing one.

---

## P14. Multimethods, hierarchies, and schemas — clarifications

**Status:** accepted (implementation notes; `PLAN.md` §8/§6, D8/D9).

1. **Library modules.** The P14 facilities live in embedded Langsam modules —
   `src/modules/multimethod.l` (`langsam.multimethod`) and
   `src/modules/schema.l` (`langsam.schema`). `src/core.l` requires and refers
   their public names, so they are available unqualified.
2. **`isa?` split.** The native type check is registered as `type-isa?`; `isa?`
   is the library function (2-arity delegates to `type-isa?`, 3-arity adds
   hierarchy derivation). The native `isa?` binding was removed and the core
   predicates now call `type-isa?`, so a library `isa?` can override cleanly.
   Type-head patterns still compile to the `ISA` opcode, unaffected.
3. **Core is the base namespace.** `resolve_var_in` now falls back to
   `langsam.core`'s *refers* as well as its own Vars, so a facility referred
   into core resolves everywhere. This is a small extension to the D7 order.
4. **Methods and cache are lists.** A multimethod stores
   `[dispatch-value method]` pairs in a list (not a map) because composite
   dispatch values such as vectors are not valid core map keys (mutable).
   `add-method`/`prefer-method` reset the cache; resolution is exact →
   ancestors → `:default`, with `invoke` ambiguity errors unless
   `prefer-method` picks a winner.
5. **Explicit hierarchies.** A hierarchy is a mutable map `{child [parent...]}`;
   each multimethod carries its own hierarchy (`make-hierarchy`/`derive`).
   `isa?` handles type descriptors (parent chain), derived values, and identity.
6. **Schemas.** `langsam.schema` provides `validate`/`valid?`/`coerce` over
   type-descriptor, `[:vector S]`, `[:map [:k S] ...]`, `[:or S ...]`, and
   `[:enum v ...]` schemas. Failures raise kind `schema` with a location and
   reason. Coercion: `Type/new` for descriptors, ordered attempts for `:or`,
   recursive for containers, validation-only for `:enum`.
7. **Libraries vs. natives (handoff).** Multimethods, hierarchies, and schemas
   are library modules. The only new natives are `type-isa?` (the
   renamed type check) and, from P13, `eq`/`cmp`/`reverse`/`read-string`/
   `symbol`/`keyword`/`require`/`in-ns`/`alias`/`refer`.

---

## P16. Literate core test — clarifications

**Status:** accepted (implementation notes; not a numbered decision).

**Plan change (2026-11-30):** P15 (the Schnell-like smoke test) is **rejected**
and deferred; Schnell is a later, separate effort. P16 replaces it with a single
literate, executable specification of the shipped language,
`tests/core_test.l`. The P15 text is retained in `PHASES.md` for when Schnell
work resumes.

1. **`tests/core_test.l`** is one Langsam script written in literate style:
   prose introduces each area, `assert` forms pin down behavior, and the file
   returns `:core-test-passed`. It is evaluated form by form, so a failure names
   the offending form.
2. **GC rooting fix.** Writing the spec surfaced a real bug: `eval_forms` held
   the pending forms and the running result in Rust locals, so a `(gc)`
   performed by one form collected the forms still to come (a stale `ObjId`
   panic). `eval_forms` now registers the forms and the running result as native
   roots (D2's explicit-roots rule); the harness roots its pre-read forms too.
3. **Finding (documented, not changed):** `copy` of a `VectorSlice` returns the
   view unchanged (a `VectorSlice`, not a `Vector`), because `copy` only
   materializes `Vector`/`Map`/`Buffer`/`Cons` and returns other values as-is.
   The spec materializes a slice with `(Vector (map ...))` when it needs a
   `Vector`.
   - *Superseded (20261218):* the materialisation idiom is no longer needed.
     `Vector`/`Tuple` now accept any iterable (including a `VectorSlice`), so
     `(Vector (slice ...))` suffices. See
     `docs/20261218-iterable-splicing/`. (`copy` of a `VectorSlice` still
     returns the view unchanged.)
