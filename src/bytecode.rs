//! Register bytecode: instruction encoding, function prototypes, and a
//! disassembler (D1).
//!
//! The format is documented in `BYTECODE.md`. An instruction is a fixed 32-bit
//! word: `opcode:u8 | A:u8 | B:u8 | C:u8`. Operands that need more than 8 bits
//! use `B` as the low byte and `C` as the high byte (`bc16`).

use std::rc::Rc;

use crate::value::{ObjId, Value};

/// Bytecode opcodes. Discriminants are the on-disk opcode numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpCode {
    /// No operation.
    Nop = 0,
    /// `R[A] = R[B]`
    Move,
    /// `R[A] = constants[bc16]`
    LoadK,
    /// `R[A] = i16(bc16) as i64`
    LoadI,
    /// `R[A] = nil`
    LoadNil,
    /// `R[A] = bool(B)`
    LoadBool,
    /// `R[A] = vector(R[A+1 .. A+1+B])`
    NewVector,
    /// `R[A] = map(R[A+1 .. A+1+2B])` as key/value pairs
    NewMap,
    /// `R[A] = R[B] + R[C]`
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    /// `R[A] = -R[B]`
    Neg,
    /// `R[A] = not R[B]`
    Not,
    /// `R[A] = R[B] == R[C]`
    Eq,
    /// `R[A] = R[B] < R[C]`
    Lt,
    Le,
    Gt,
    Ge,
    /// `pc += i16(bc16)`
    Jmp,
    /// `if truthy(R[A]) pc += i16(bc16)`
    JmpIf,
    /// `if falsey(R[A]) pc += i16(bc16)`
    JmpIfNot,
    /// `R[A] = call(R[A], R[A+1 .. A+1+B]); C results`
    Call,
    /// Tail call `R[A]` with `B` arguments, reusing the current frame.
    TailCall,
    /// Return `B` values starting at `R[A]`.
    Return,
    /// `R[A] = closure(protos[B])`
    Closure,
    /// `R[A] = upvalues[B]`
    GetUpval,
    /// `upvalues[B] = R[A]`
    SetUpval,
    /// `R[A] = constants[bc16].root` (a Var)
    GetVar,
    /// `constants[bc16].root = R[A]` (a Var)
    SetVar,
    /// Close every open upvalue at or above `R[A]`'s stack slot.
    Close,
    /// Abort the current evaluation with a `bind` error.
    BindFail,
    /// `R[A] = length(R[B])`, or `-1` for a non-sequence.
    Len,
    /// `R[A] = element R[C] of R[B]` (0-based; `nil` when absent).
    Elem,
    /// `R[A] = list of elements of R[B] from index R[C]`.
    Rest,
    /// `R[A] = isa?(R[B], R[C])`
    Isa,
    /// `R[A] = cons(R[B], R[C])`
    Cons,
    /// `R[A] = concat(sequence R[B], list R[C])` as a list
    Append,
    /// `R[A] = vector of the elements of sequence R[B]`
    ToVector,
    /// `R[A] = tuple(R[A+1 .. A+1+B])`
    NewTuple,
    /// `R[A] = struct(R[A+1 .. A+1+2B])` as key/value pairs
    NewStruct,
    /// `R[A] = tuple of the elements of sequence R[B]`
    ToTuple,
}

impl OpCode {
    /// Decode an opcode byte.
    pub fn from_u8(byte: u8) -> Option<OpCode> {
        Some(match byte {
            0 => OpCode::Nop,
            1 => OpCode::Move,
            2 => OpCode::LoadK,
            3 => OpCode::LoadI,
            4 => OpCode::LoadNil,
            5 => OpCode::LoadBool,
            6 => OpCode::NewVector,
            7 => OpCode::NewMap,
            8 => OpCode::Add,
            9 => OpCode::Sub,
            10 => OpCode::Mul,
            11 => OpCode::Div,
            12 => OpCode::Mod,
            13 => OpCode::Neg,
            14 => OpCode::Not,
            15 => OpCode::Eq,
            16 => OpCode::Lt,
            17 => OpCode::Le,
            18 => OpCode::Gt,
            19 => OpCode::Ge,
            20 => OpCode::Jmp,
            21 => OpCode::JmpIf,
            22 => OpCode::JmpIfNot,
            23 => OpCode::Call,
            24 => OpCode::TailCall,
            25 => OpCode::Return,
            26 => OpCode::Closure,
            27 => OpCode::GetUpval,
            28 => OpCode::SetUpval,
            29 => OpCode::GetVar,
            30 => OpCode::SetVar,
            31 => OpCode::Close,
            32 => OpCode::BindFail,
            33 => OpCode::Len,
            34 => OpCode::Elem,
            35 => OpCode::Rest,
            36 => OpCode::Isa,
            37 => OpCode::Cons,
            38 => OpCode::Append,
            39 => OpCode::ToVector,
            40 => OpCode::NewTuple,
            41 => OpCode::NewStruct,
            42 => OpCode::ToTuple,
            _ => return None,
        })
    }

    /// The mnemonic used by the disassembler.
    pub fn name(self) -> &'static str {
        match self {
            OpCode::Nop => "NOP",
            OpCode::Move => "MOVE",
            OpCode::LoadK => "LOADK",
            OpCode::LoadI => "LOADI",
            OpCode::LoadNil => "LOADNIL",
            OpCode::LoadBool => "LOADBOOL",
            OpCode::NewVector => "NEWVECTOR",
            OpCode::NewMap => "NEWMAP",
            OpCode::NewTuple => "NEWTUPLE",
            OpCode::NewStruct => "NEWSTRUCT",
            OpCode::Add => "ADD",
            OpCode::Sub => "SUB",
            OpCode::Mul => "MUL",
            OpCode::Div => "DIV",
            OpCode::Mod => "MOD",
            OpCode::Neg => "NEG",
            OpCode::Not => "NOT",
            OpCode::Eq => "EQ",
            OpCode::Lt => "LT",
            OpCode::Le => "LE",
            OpCode::Gt => "GT",
            OpCode::Ge => "GE",
            OpCode::Jmp => "JMP",
            OpCode::JmpIf => "JMPIF",
            OpCode::JmpIfNot => "JMPIFNOT",
            OpCode::Call => "CALL",
            OpCode::TailCall => "TAILCALL",
            OpCode::Return => "RETURN",
            OpCode::Closure => "CLOSURE",
            OpCode::GetUpval => "GETUPVAL",
            OpCode::SetUpval => "SETUPVAL",
            OpCode::GetVar => "GETVAR",
            OpCode::SetVar => "SETVAR",
            OpCode::Close => "CLOSE",
            OpCode::BindFail => "BINDFAIL",
            OpCode::Len => "LEN",
            OpCode::Elem => "ELEM",
            OpCode::Rest => "REST",
            OpCode::Isa => "ISA",
            OpCode::Cons => "CONS",
            OpCode::Append => "APPEND",
            OpCode::ToVector => "TOVECTOR",
            OpCode::ToTuple => "TOTUPLE",
        }
    }
}

/// Encode an instruction.
pub fn encode(op: OpCode, a: u8, b: u8, c: u8) -> u32 {
    (op as u32) | ((a as u32) << 8) | ((b as u32) << 16) | ((c as u32) << 24)
}

/// The opcode of an instruction.
pub fn op_of(instruction: u32) -> OpCode {
    OpCode::from_u8((instruction & 0xFF) as u8).expect("invalid opcode")
}

/// The `A` operand.
pub fn a_of(instruction: u32) -> u8 {
    ((instruction >> 8) & 0xFF) as u8
}

/// The `B` operand.
pub fn b_of(instruction: u32) -> u8 {
    ((instruction >> 16) & 0xFF) as u8
}

/// The `C` operand.
pub fn c_of(instruction: u32) -> u8 {
    ((instruction >> 24) & 0xFF) as u8
}

/// The combined 16-bit `B`/`C` operand.
pub fn bc16(instruction: u32) -> u16 {
    (((instruction >> 16) & 0xFF) as u16) | ((((instruction >> 24) & 0xFF) as u16) << 8)
}

/// The combined `B`/`C` operand interpreted as a signed 16-bit value.
pub fn sbx16(instruction: u32) -> i16 {
    bc16(instruction) as i16
}

/// Overwrite the combined `B`/`C` operand.
pub fn set_bc16(instruction: &mut u32, value: u16) {
    *instruction = (*instruction & 0x0000_FFFF) | ((value as u32) << 16);
}

/// How a closure captures one upvalue from its enclosing function (D1, P4
/// closed-by-value capture).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpvalueSpec {
    /// Capture the value of the enclosing frame's register.
    ParentLocal(u16),
    /// Capture the value of the enclosing frame's upvalue.
    ParentUpvalue(u16),
}

/// One exception-table entry (P12, D3).
///
/// A handler covers the half-open instruction range `[start, end)`. When an
/// exception escapes an instruction in that range, the VM stores the payload in
/// register `register` and jumps to `target`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Handler {
    /// First covered instruction (inclusive).
    pub start: u32,
    /// One past the last covered instruction (exclusive).
    pub end: u32,
    /// Where to resume.
    pub target: u32,
    /// Register that receives the exception payload.
    pub register: u8,
}

/// A compiled function.
#[derive(Debug)]
pub struct FunctionProto {
    /// Debug name, if any.
    pub name: Option<Box<str>>,
    /// Number of required parameters.
    pub arity: u8,
    /// Largest accepted argument count without a `&` rest parameter.
    pub max_arity: u8,
    /// Whether the function accepts extra arguments (a `&` rest parameter).
    pub variadic: bool,
    /// Number of registers the frame needs.
    pub max_registers: u16,
    /// Constant pool.
    pub constants: Vec<Value>,
    /// Encoded instructions.
    pub code: Vec<u32>,
    /// How this function captures its upvalues from the enclosing frame.
    pub upvalue_specs: Vec<UpvalueSpec>,
    /// Nested function prototypes, referenced by `CLOSURE`.
    pub protos: Vec<Rc<FunctionProto>>,
    /// Exception table (P12).
    pub handlers: Vec<Handler>,
}

impl FunctionProto {
    /// The innermost handler covering `pc`, if any.
    ///
    /// Nested handlers can share a `start`, so ties are broken by the smallest
    /// range (the innermost).
    pub fn find_handler(&self, pc: u32) -> Option<&Handler> {
        self.handlers
            .iter()
            .filter(|handler| handler.start <= pc && pc < handler.end)
            .min_by_key(|handler| (std::cmp::Reverse(handler.start), handler.end))
    }
    /// Whether the callee receives its arguments packed into a list at `R[0]`
    /// (functions with `&opt` or `&` parameters bind the parameter vector as a
    /// pattern against that list).
    pub fn pack_args(&self) -> bool {
        self.variadic || self.max_arity > self.arity
    }

    /// Visit every heap value reachable through this prototype's constants,
    /// including nested prototypes.
    pub fn trace_constants(&self, visit: &mut dyn FnMut(ObjId)) {
        for constant in &self.constants {
            constant.trace(visit);
        }
        for nested in &self.protos {
            nested.trace_constants(visit);
        }
    }

    /// Append every constant (recursively) to `out`.
    pub fn collect_constants(&self, out: &mut Vec<Value>) {
        out.extend_from_slice(&self.constants);
        for nested in &self.protos {
            nested.collect_constants(out);
        }
    }
}

/// Render a prototype and its nested prototypes as text.
pub fn disassemble(proto: &FunctionProto) -> String {
    let mut out = String::new();
    write_proto(proto, 0, &mut out);
    out
}

fn write_proto(proto: &FunctionProto, depth: usize, out: &mut String) {
    let indent = "  ".repeat(depth);
    let name = proto.name.as_deref().unwrap_or("<anonymous>");
    out.push_str(&format!(
        "{indent}function {name} (arity {}, registers {}, upvalues {})\n",
        proto.arity,
        proto.max_registers,
        proto.upvalue_specs.len()
    ));
    for (pc, &instruction) in proto.code.iter().enumerate() {
        let op = op_of(instruction);
        let a = a_of(instruction);
        let b = b_of(instruction);
        let c = c_of(instruction);
        let operands = match op {
            OpCode::LoadK | OpCode::LoadI | OpCode::Jmp | OpCode::JmpIf | OpCode::JmpIfNot => {
                format!("{} {}", a, sbx16(instruction))
            }
            OpCode::Nop | OpCode::LoadNil | OpCode::Close => format!("{a}"),
            OpCode::BindFail => String::new(),
            OpCode::GetVar | OpCode::SetVar => format!("{a} {}", bc16(instruction)),
            OpCode::Move
            | OpCode::Neg
            | OpCode::Not
            | OpCode::GetUpval
            | OpCode::SetUpval
            | OpCode::Closure
            | OpCode::LoadBool
            | OpCode::NewVector
            | OpCode::NewTuple
            | OpCode::TailCall
            | OpCode::Return
            | OpCode::Len
            | OpCode::ToVector
            | OpCode::ToTuple => format!("{a} {b}"),
            _ => format!("{a} {b} {c}"),
        };
        out.push_str(&format!(
            "{indent}  {pc:04}  {:<10} {operands}\n",
            op.name()
        ));
    }
    for handler in &proto.handlers {
        out.push_str(&format!(
            "{indent}  handler [{}..{}) -> {} (register {})\n",
            handler.start, handler.end, handler.target, handler.register
        ));
    }
    for nested in &proto.protos {
        write_proto(nested, depth + 1, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_round_trips() {
        for op in [
            OpCode::Nop,
            OpCode::Move,
            OpCode::LoadK,
            OpCode::LoadI,
            OpCode::LoadNil,
            OpCode::LoadBool,
            OpCode::NewVector,
            OpCode::NewMap,
            OpCode::NewTuple,
            OpCode::NewStruct,
            OpCode::Add,
            OpCode::Sub,
            OpCode::Mul,
            OpCode::Div,
            OpCode::Mod,
            OpCode::Neg,
            OpCode::Not,
            OpCode::Eq,
            OpCode::Lt,
            OpCode::Le,
            OpCode::Gt,
            OpCode::Ge,
            OpCode::Jmp,
            OpCode::JmpIf,
            OpCode::JmpIfNot,
            OpCode::Call,
            OpCode::TailCall,
            OpCode::Return,
            OpCode::Closure,
            OpCode::GetUpval,
            OpCode::SetUpval,
            OpCode::GetVar,
            OpCode::SetVar,
            OpCode::Close,
            OpCode::BindFail,
            OpCode::Len,
            OpCode::Elem,
            OpCode::Rest,
            OpCode::Isa,
            OpCode::Cons,
            OpCode::Append,
            OpCode::ToVector,
            OpCode::ToTuple,
        ] {
            let instruction = encode(op, 1, 2, 3);
            assert_eq!(op_of(instruction), op);
            assert_eq!(a_of(instruction), 1);
            assert_eq!(b_of(instruction), 2);
            assert_eq!(c_of(instruction), 3);
            assert_eq!(bc16(instruction), 0x0302);
        }
    }

    #[test]
    fn signed_operands_round_trip() {
        for value in [-32768i16, -1, 0, 1, 32767] {
            let mut instruction = encode(OpCode::Jmp, 0, 0, 0);
            set_bc16(&mut instruction, value as u16);
            assert_eq!(sbx16(instruction), value);
            assert_eq!(bc16(instruction), value as u16);
        }
    }

    #[test]
    fn disassembler_mentions_opcodes() {
        let proto = FunctionProto {
            max_arity: 0,
            variadic: false,
            name: Some("f".into()),
            arity: 1,
            max_registers: 2,
            constants: vec![Value::int(7)],
            code: vec![
                encode(OpCode::LoadK, 0, 0, 0),
                encode(OpCode::Return, 0, 1, 0),
            ],
            upvalue_specs: vec![],
            protos: vec![],
            handlers: vec![],
        };
        let text = disassemble(&proto);
        assert!(text.contains("function f"));
        assert!(text.contains("LOADK"));
        assert!(text.contains("RETURN"));
    }
}
