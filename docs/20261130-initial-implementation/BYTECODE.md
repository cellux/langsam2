# Langsam Bytecode Format (v1)

This document specifies the register bytecode produced by the P4 compiler and
executed by the P4 VM (decision `D1`). It is written to be independent of Rust
object layouts so that a later Grund/Schnell implementation can reproduce it.
Serialization/loading of precompiled bytecode is a non-goal for the initial
implementation; only the *format* is fixed here.

## Machine model

- One contiguous value stack. A call frame is a fixed-size window
  `stack[base .. base + max_registers]`.
- Registers are addressed by `u8` index within the frame.
- Instructions are fixed 32-bit words. There is no variable-length encoding.
- Values are the runtime `Value` model (D2): `nil`, `Boolean`, `Int`, `UInt`,
  `Float`, `Char`, and references to heap objects (strings, symbols, keywords,
  conses, vectors, maps, buffers, functions, …).

## Instruction encoding

An instruction is a little-endian 32-bit word:

```
bits  0..7   opcode
bits  8..15  A
bits 16..23  B
bits 24..31  C
```

For instructions whose second operand is 16 bits, `B` is the low byte and `C`
the high byte:

```
bc16 = B | (C << 8)          ; unsigned 16-bit
sbx16 = (i16) bc16           ; signed 16-bit (two's complement)
```

Instruction number `n` is at code offset `n`. `pc` is advanced past the
instruction before a jump offset is applied, so a jump with offset `o` targets
`pc + o`.

## Constant pool

Each function has a constant pool `constants: Value[]`, indexed by a 16-bit
value. Constants hold literals that are not immediates: strings, symbols,
keywords, quoted data, large integers, and non-finite floats. `LOADK` reads a
constant; `LOADI` loads a small signed integer immediate directly.

## Calling convention

`CALL A B C`:

- the callee is in `R[A]`;
- the arguments are in `R[A+1 .. A+1+B]`;
- the callee frame base is `A+1`, so the arguments are its first `B` registers;
- the callee writes its results starting at `R[A]` in the caller (the P4
  compiler always requests one result).

`TAILCALL A B` uses the same operand layout but reuses the current frame: the
`B` arguments are moved down to `R[0]`, the current frame's function and
upvalues are replaced, and `pc` is reset. The frame's caller information is
unchanged, so a chain of tail calls returns directly to the original caller in
constant stack space.

`RETURN A B` returns the `B` values starting at `R[A]`.

Arity is fixed in P4: `B` must equal the callee's `arity`, otherwise an `arity`
exception is raised. Rest parameters and multiple arities are deferred.

## Frames, closures, and upvalues

Each function prototype records:

- `name: Option<string>` — debug name;
- `arity: u8` — number of fixed parameters;
- `max_registers: u16` — frame size;
- `constants: Value[]`;
- `code: u32[]`;
- `upvalue_specs: UpvalueSpec[]` — how to capture upvalues from the enclosing
  frame;
- `protos: FunctionProto[]` — nested prototypes referenced by `CLOSURE`.

`UpvalueSpec` is one of:

- `ParentLocal(register)` — capture the value of the enclosing frame's register
  at `CLOSURE` time;
- `ParentUpvalue(index)` — capture the value of the enclosing frame's upvalue at
  `CLOSURE` time.

`CLOSURE A B` creates a function object from `protos[B]`, capturing one value
per spec.

> **P4 limitation.** Upvalues are captured **by value** at `CLOSURE` time
> (closed upvalues). `D1` describes Lua-style *open* upvalues that share a
> mutable cell with the enclosing frame; that is only observable once `set!` and
> `let` exist, and lands in P5. `SETUPVAL` is encoded but not yet emitted by the
> compiler.

## Opcodes

| # | Mnemonic | Operands | Effect |
|---|---|---|---|
| 0 | `NOP` | — | No operation. |
| 1 | `MOVE` | A B | `R[A] = R[B]` |
| 2 | `LOADK` | A bc16 | `R[A] = constants[bc16]` |
| 3 | `LOADI` | A sbx16 | `R[A] = (i64) sbx16` |
| 4 | `LOADNIL` | A | `R[A] = nil` |
| 5 | `LOADBOOL` | A B | `R[A] = (B != 0)` |
| 6 | `NEWVECTOR` | A B | `R[A] = mutable vector(R[A+1 .. A+1+B])` |
| 7 | `NEWMAP` | A B | `R[A] = mutable map of B key/value pairs from `R[A+1 .. A+1+2B]` (hashes each key, later duplicates win) |
| 8 | `ADD` | A B C | `R[A] = R[B] + R[C]` |
| 9 | `SUB` | A B C | `R[A] = R[B] - R[C]` |
| 10 | `MUL` | A B C | `R[A] = R[B] * R[C]` |
| 11 | `DIV` | A B C | `R[A] = R[B] / R[C]` |
| 12 | `MOD` | A B C | `R[A] = R[B] mod R[C]` |
| 13 | `NEG` | A B | `R[A] = -R[B]` |
| 14 | `NOT` | A B | `R[A] = not R[B]` (truthiness) |
| 15 | `EQ` | A B C | `R[A] = (R[B] == R[C])` |
| 16 | `LT` | A B C | `R[A] = (R[B] < R[C])` |
| 17 | `LE` | A B C | `R[A] = (R[B] <= R[C])` |
| 18 | `GT` | A B C | `R[A] = (R[B] > R[C])` |
| 19 | `GE` | A B C | `R[A] = (R[B] >= R[C])` |
| 20 | `JMP` | sbx16 | `pc += sbx16` |
| 21 | `JMPIF` | A sbx16 | if truthy(`R[A]`) then `pc += sbx16` |
| 22 | `JMPIFNOT` | A sbx16 | if falsey(`R[A]`) then `pc += sbx16` |
| 23 | `CALL` | A B C | call `R[A]` with `B` args; `C` results at `R[A]` |
| 24 | `TAILCALL` | A B | tail call `R[A]` with `B` args |
| 25 | `RETURN` | A B | return `B` values from `R[A]` |
| 26 | `CLOSURE` | A B | `R[A] = closure(protos[B])` |
| 27 | `GETUPVAL` | A B | `R[A] = upvalues[B]` |
| 28 | `SETUPVAL` | A B | `upvalues[B] = R[A]` |
| 29 | `GETVAR` | A bc16 | `R[A] = constants[bc16].root` (a Var) |
| 30 | `SETVAR` | A bc16 | `constants[bc16].root = R[A]` (a Var) |
| 31 | `CLOSE` | A | Close every open upvalue at or above `R[A]`'s stack slot. |
| 32 | `BINDFAIL` | — | Abort evaluation with a `bind` error. |
| 33 | `LEN` | A B | `R[A]` = length of `R[B]` (`Int`), or `-1` for a non-sequence. |
| 34 | `ELEM` | A B C | `R[A]` = 0-based element `R[C]` of `R[B]` (`nil` when absent). |
| 35 | `REST` | A B C | `R[A]` = list of elements of `R[B]` from index `R[C]`. |
| 36 | `ISA` | A B C | `R[A] = isa?(R[B], R[C])`. |
| 37 | `CONS` | A B C | `R[A] = cons(R[B], R[C])`. |
| 38 | `APPEND` | A B C | `R[A]` = list of the elements of sequence `R[B]` followed by list `R[C]`. |
| 39 | `TOVECTOR` | A B | `R[A]` = vector of the elements of sequence `R[B]`. |
| 40 | `NEWTUPLE` | A B | `R[A] = tuple(R[A+1 .. A+1+B])` |
| 41 | `NEWSTRUCT` | A B | `R[A] = struct` of `B` key/value pairs from `R[A+1 .. A+1+2B]` (hashes each key; later duplicates win) |
| 42 | `TOTUPLE` | A B | `R[A]` = tuple of the elements of sequence `R[B]`. |

### Truthiness

Only `nil` and `false` are falsey. Every other value — including `0`, `0.0`,
`""`, `[]`, and `{}` — is truthy (`PLAN.md` §5).

### Exception table (P12)

Each prototype carries a list of handlers `{ start, end, target, register }`.
A handler covers the half-open instruction range `[start, end)`. When an
instruction in that range raises — either a Rust operation (converted to a
`(kind . message)` payload) or an explicit `throw` — the VM:

1. selects the innermost covering handler (largest `start`, then smallest
   `end`);
2. stores the exception payload in `register`;
3. sets the frame's `pc` to `target`.

If no frame has a covering handler, the frames are unwound (closing upvalues)
and the exception escapes `run` as `Error::Thrown(payload)`.

`try`/`catch`/`finally` lower to this table: the body range points at the catch
dispatch (or a throw stub when there is no catch), each catch body has its own
entry pointing at the throw stub, and `finally` is a shared block entered via a
reserved pending-action register (0 normal, 1 return, 2 throw). There is no
`THROW` opcode: `throw` is an ordinary native that returns `Error::Thrown`, and
rethrow sites call it again.

### Arithmetic and the protocol fallback

`ADD`/`SUB`/`MUL`/`DIV`/`MOD` have a fast path for numeric operands (D4):

- `Int`/`Int` → wrapping `Int`; `UInt`/`UInt` → wrapping `UInt`;
- `Float` with any numeric → `Float`;
- `Int` mixed with `UInt` raises a `cast` exception (explicit conversion
  required);
- division or modulo by zero raises `div`/`mod`.

When either operand is not numeric, the VM invokes the **protocol fallback**
hook. In P4 this hook was a stub that raised a `proto` exception; P9 implements
real protocol dispatch, and the fallback now raises `protocol` (the P4 `proto`
kind was an abbreviation of it).

`EQ` compares values with identity/equivalence (`eq`): immediates by value, heap
values by handle. Strings are compared by content; structural equality for
lists/vectors/maps is completed in P8. `LT`/`LE`/`GT`/`GE` compare numbers with
the D4 total order (NaN sorts after all numbers and equals itself); non-numeric
operands reach the protocol fallback.

### Pattern matching (P6)

`LEN`/`ELEM`/`REST`/`ISA` support compiled pattern matching (D9). `LEN` returns
`-1` for a non-sequence, so a single `LT length, required` check rejects both
non-sequences and short sequences. `ELEM` is safe out of range (`nil`).
`BINDFAIL` aborts with a `bind` error; real exceptions and unwinding arrive in
P12. The pattern language is documented in `CORE.md`.

### Quasiquote (P7)

`CONS`/`APPEND`/`TOVECTOR`/`TOTUPLE`/`NEWMAP`/`NEWSTRUCT` build quasiquoted
structures. A quasiquoted list is assembled right-to-left with `CONS`; `,@`
uses `APPEND` to splice a sequence in front of the accumulator. Quasiquoted
vectors and tuples are built as a list and converted with
`TOVECTOR`/`TOTUPLE`; quasiquoted maps and structs are assembled through
`NEWMAP`/`NEWSTRUCT`.

### Calling convention and variadic functions (P7)

A prototype has a required `arity` and a `variadic` flag. A call supplies `B`
arguments starting at `R[A+1]`. A non-variadic callee requires `B == arity`; a
variadic callee (a `&` rest parameter) requires `B >= arity` and the VM packs
`R[A+1+arity .. A+1+B]` into a list in `R[A+1+arity]`, where the rest pattern is
bound.

## Disassembly

`langsam --dump-bytecode -e '<expr>'` (or with a `SCRIPT`) prints a readable
listing produced by `bytecode::disassemble`:

```
function <main> (arity 0, registers 2, upvalues 0)
  0000  LOADI      0 1
  0001  LOADI      1 2
  0002  ADD        0 0 1
  0003  RETURN     0 1
```

Nested prototypes are printed indented beneath their parent.

## Deferred

- bytecode serialization and precompiled module loading;
- a standalone generic `PROTO` instruction (P9);
- exception tables and unwinding (P12);
- `&opt` parameters, map/`:keys`, `cons`, `and`/`or`, `pred`, and `guard`
  pattern compilation (P11);
- multiple arities and optimized register allocation.
