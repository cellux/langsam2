//! A simple single-pass compiler from reader forms to register bytecode (P4/P5).
//!
//! Expressions compile into the lowest free register; scratch registers are
//! freed by a stack discipline. Calls in tail position compile to `TAILCALL`.
//! P5 adds `def`, `let`, `defn`/`defn-`, `ns`, and Var resolution (D6/D7).
//! `defn` is expanded by a minimal hand-rolled expander; full macro tooling is
//! P7.

use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::{encode, set_bc16, FunctionProto, OpCode, UpvalueSpec};
use crate::error::{Error, Result};
use crate::heap::Object;
use crate::value::{ObjId, Value};
use crate::vm::Vm;

/// Pre-allocated binding registers for an `or` pattern (name -> register).
type BindTargets<'a> = Option<&'a HashMap<Box<str>, u16>>;

/// Compile a sequence of top-level forms into a prototype.
pub fn compile_program(vm: &mut Vm, forms: &[Value]) -> Result<Rc<FunctionProto>> {
    let mut compiler = Compiler::new(vm);
    compiler.compile_top_level(forms)?;
    Ok(compiler.finish())
}

struct Local {
    name: Box<str>,
    register: u16,
}

struct FuncState {
    name: Option<Box<str>>,
    arity: u8,
    max_arity: u8,
    variadic: bool,
    code: Vec<u32>,
    constants: Vec<Value>,
    protos: Vec<Rc<FunctionProto>>,
    locals: Vec<Local>,
    upvalues: Vec<UpvalueSpec>,
    next_register: u16,
    max_register: u16,
    /// Lowest register available for temporaries (above parameters and the
    /// return slot).
    base_register: u16,
    /// Reserved register that carries a pending `return` value across a
    /// `finally` (P12).
    return_slot: u16,
    /// Exception table under construction.
    handlers: Vec<crate::bytecode::Handler>,
    /// Active `finally` scopes, innermost last (P12).
    finallys: Vec<FinallyScope>,
    active_finallys: Vec<usize>,
}

/// Bookkeeping for one `try` with a `finally` clause (P12).
struct FinallyScope {
    /// Register holding the pending action: 0 normal, 1 return, 2 throw.
    pending_reg: u16,
    /// Jumps into the finally block (normal completion and catch handlers).
    entry_jumps: Vec<usize>,
    /// Jumps from `return` statements that target this finally.
    return_jumps: Vec<usize>,
    /// Handler-table entries whose target is this try's throw stub.
    handler_indices: Vec<usize>,
    /// Jumps to the try's `end` label.
    end_jumps: Vec<usize>,
}

/// One `&opt` entry: a pattern, a default expression, and an optional
/// presence-flag symbol.
struct OptionalPattern {
    pattern: Value,
    default: Value,
    flag: Option<Value>,
}

enum NameRef {
    Local(u16),
    Upvalue(u16),
    Var(ObjId),
}

struct Compiler<'v> {
    vm: &'v mut Vm,
    funcs: Vec<FuncState>,
    current_ns: ObjId,
    macro_depth: usize,
}

/// Maximum macro-expansion recursion depth before the compiler gives up.
const MAX_MACRO_DEPTH: usize = 200;

impl<'v> Compiler<'v> {
    fn new(vm: &'v mut Vm) -> Self {
        let current_ns = vm.current_namespace();
        Compiler {
            vm,
            current_ns,
            macro_depth: 0,
            funcs: vec![FuncState {
                name: Some("<main>".into()),
                arity: 0,
                max_arity: 0,
                variadic: false,
                code: Vec::new(),
                constants: Vec::new(),
                protos: Vec::new(),
                locals: Vec::new(),
                upvalues: Vec::new(),
                next_register: 1,
                max_register: 1,
                base_register: 1,
                return_slot: 0,
                handlers: Vec::new(),
                finallys: Vec::new(),
                active_finallys: Vec::new(),
            }],
        }
    }

    fn func(&self) -> &FuncState {
        self.funcs.last().expect("compiler has a function state")
    }

    fn func_mut(&mut self) -> &mut FuncState {
        self.funcs
            .last_mut()
            .expect("compiler has a function state")
    }

    // ------------------------------------------------------------------
    // Emit helpers
    // ------------------------------------------------------------------

    fn emit(&mut self, op: OpCode, a: u8, b: u8, c: u8) -> usize {
        let func = self.func_mut();
        func.code.push(encode(op, a, b, c));
        func.code.len() - 1
    }

    fn emit_jump(&mut self, op: OpCode, a: u8) -> usize {
        self.emit(op, a, 0, 0)
    }

    fn patch_jump_to(&mut self, index: usize, target: usize) {
        let func = self.func_mut();
        let offset = (target as isize - (index as isize + 1)) as i16;
        set_bc16(&mut func.code[index], offset as u16);
    }

    fn patch_jump(&mut self, index: usize) {
        let target = self.func().code.len();
        self.patch_jump_to(index, target);
    }

    fn reserve(&mut self) -> Result<u16> {
        let func = self.func_mut();
        if func.next_register > u8::MAX as u16 {
            return Err(syntax("too many live registers"));
        }
        let register = func.next_register;
        func.next_register += 1;
        if func.next_register > func.max_register {
            func.max_register = func.next_register;
        }
        Ok(register)
    }

    fn free_to(&mut self, mark: u16) {
        self.func_mut().next_register = mark;
    }

    /// The base register of a contiguous operand region (callee + args, or
    /// vector/map elements). Reuses `dst` when it is already the top register;
    /// otherwise allocates a fresh region so the operands stay consecutive.
    fn region_base(&mut self, dst: u16) -> Result<u16> {
        let mark = self.func().next_register;
        if dst + 1 == mark {
            Ok(dst)
        } else {
            self.reserve()
        }
    }

    fn load_constant(&mut self, dst: u16, value: Value) {
        match value {
            Value::Nil => {
                self.emit(OpCode::LoadNil, dst as u8, 0, 0);
            }
            Value::Bool(b) => {
                self.emit(OpCode::LoadBool, dst as u8, b as u8, 0);
            }
            Value::Int(i) if i >= i16::MIN as i64 && i <= i16::MAX as i64 => {
                let immediate = i as i16 as u16;
                self.emit(
                    OpCode::LoadI,
                    dst as u8,
                    (immediate & 0xFF) as u8,
                    (immediate >> 8) as u8,
                );
            }
            other => {
                let index = self.add_constant(other);
                self.emit(
                    OpCode::LoadK,
                    dst as u8,
                    (index & 0xFF) as u8,
                    (index >> 8) as u8,
                );
            }
        }
    }

    fn add_constant(&mut self, value: Value) -> u16 {
        let func = self.func_mut();
        func.constants.push(value);
        (func.constants.len() - 1) as u16
    }

    // ------------------------------------------------------------------
    // Top level
    // ------------------------------------------------------------------

    fn compile_top_level(&mut self, forms: &[Value]) -> Result<()> {
        if forms.is_empty() {
            self.emit(OpCode::LoadNil, 0, 0, 0);
            self.emit(OpCode::Return, 0, 1, 0);
            return Ok(());
        }
        let base = self.func().base_register;
        let mut last = 0u16;
        for form in forms {
            self.free_to(base);
            last = self.compile_expr(*form)?;
        }
        self.emit(OpCode::Return, last as u8, 1, 0);
        Ok(())
    }

    fn finish(mut self) -> Rc<FunctionProto> {
        let state = self.funcs.pop().expect("compiler has a function state");
        Rc::new(FunctionProto {
            name: state.name,
            arity: state.arity,
            max_arity: state.max_arity,
            variadic: state.variadic,
            max_registers: state.max_register,
            constants: state.constants,
            code: state.code,
            upvalue_specs: state.upvalues,
            protos: state.protos,
            handlers: state.handlers,
        })
    }

    // ------------------------------------------------------------------
    // Expressions
    // ------------------------------------------------------------------

    fn compile_expr(&mut self, form: Value) -> Result<u16> {
        let dst = self.reserve()?;
        self.compile_expr_into(form, dst)?;
        Ok(dst)
    }

    fn compile_expr_into(&mut self, form: Value, dst: u16) -> Result<()> {
        let mark = self.func().next_register;
        let result = self.compile_expr_inner(form, dst, false);
        self.free_to(mark);
        result
    }

    fn compile_tail_into(&mut self, form: Value, dst: u16) -> Result<()> {
        let mark = self.func().next_register;
        let result = self.compile_expr_inner(form, dst, true);
        self.free_to(mark);
        result
    }

    fn compile_expr_inner(&mut self, form: Value, dst: u16, tail: bool) -> Result<()> {
        match form {
            Value::Nil
            | Value::Bool(_)
            | Value::Int(_)
            | Value::UInt(_)
            | Value::Float(_)
            | Value::Char(_) => {
                self.load_constant(dst, form);
                Ok(())
            }
            Value::Ref(id) => {
                if let Some((namespace, name)) = self.vm.symbol_parts(form) {
                    let namespace = namespace.map(str::to_string);
                    let name = name.to_string();
                    return self.compile_symbol(namespace.as_deref(), &name, dst);
                }
                if let Some(items) = self.vm.list_to_vec(form) {
                    return self.compile_list(dst, &items, tail);
                }
                match self.vm.obj(id) {
                    Object::Tuple(items) => {
                        let items = items.clone();
                        return self.compile_tuple(dst, &items);
                    }
                    Object::Struct(map) => {
                        let entries = map.live_entries();
                        return self.compile_struct(dst, &entries);
                    }
                    _ => {}
                }
                if let Some(items) = self.vm.vector_items(id) {
                    return self.compile_vector(dst, &items);
                }
                if let Some(entries) = self.vm.map_entries(id) {
                    return self.compile_map(dst, &entries);
                }
                self.load_constant(dst, form);
                Ok(())
            }
        }
    }

    fn compile_symbol(&mut self, namespace: Option<&str>, name: &str, dst: u16) -> Result<()> {
        match self.resolve_name(namespace, name)? {
            NameRef::Local(register) => {
                self.emit(OpCode::Move, dst as u8, register as u8, 0);
            }
            NameRef::Upvalue(index) => {
                self.emit(OpCode::GetUpval, dst as u8, index as u8, 0);
            }
            NameRef::Var(var) => {
                let index = self.add_constant(Value::object(var));
                self.emit(
                    OpCode::GetVar,
                    dst as u8,
                    (index & 0xFF) as u8,
                    (index >> 8) as u8,
                );
            }
        }
        Ok(())
    }

    fn compile_list(&mut self, dst: u16, items: &[Value], tail: bool) -> Result<()> {
        if items.is_empty() {
            self.emit(OpCode::LoadNil, dst as u8, 0, 0);
            return Ok(());
        }
        let head = items[0];
        let args = &items[1..];
        if let Some((namespace, local)) = self.vm.symbol_parts(head) {
            let namespace = namespace.map(str::to_string);
            let local = local.to_string();
            if let Ok(NameRef::Var(var)) = self.resolve_name(namespace.as_deref(), &local) {
                if self.vm.var_is_macro(var) {
                    return self.expand_macro(dst, var, &local, args, tail);
                }
            }
            // Special forms are recognized by unqualified head names only;
            // a qualified head is always an ordinary call.
            if namespace.is_some() {
                return self.compile_call(dst, head, args, tail);
            }
            match local.as_str() {
                "quote" => return self.compile_quote(dst, args),
                "quasiquote" => return self.compile_quasiquote_form(dst, args),
                "if" => return self.compile_if(dst, args, tail),
                "do" => return self.compile_do(dst, args, tail),
                "while" => return self.compile_while(dst, args),
                "let" => return self.compile_let(dst, args, tail),
                "if-let" => return self.compile_if_let(dst, args, tail),
                "if-match" => return self.compile_if_match(dst, args, tail),
                "def" => return self.compile_def(dst, args),
                "defmacro" => return self.compile_defmacro(dst, args),
                "set!" => return self.compile_set(dst, args),
                "try" => return self.compile_try(dst, args),
                "return" => return self.compile_return(dst, args),
                "ns" => return self.compile_ns(dst, args),
                "fn" => return self.compile_fn(dst, args),
                "+" => return self.compile_arith(dst, OpCode::Add, args),
                "-" => return self.compile_arith(dst, OpCode::Sub, args),
                "*" => return self.compile_arith(dst, OpCode::Mul, args),
                "/" => return self.compile_arith(dst, OpCode::Div, args),
                "mod" => return self.compile_arith(dst, OpCode::Mod, args),
                "=" => return self.compile_eq(dst, args, false),
                "not=" => return self.compile_eq(dst, args, true),
                "<" => return self.compile_compare(dst, OpCode::Lt, args),
                "<=" => return self.compile_compare(dst, OpCode::Le, args),
                ">" => return self.compile_compare(dst, OpCode::Gt, args),
                ">=" => return self.compile_compare(dst, OpCode::Ge, args),
                "not" => return self.compile_not(dst, args),
                _ => {}
            }
        }
        self.compile_call(dst, head, args, tail)
    }

    fn compile_call(&mut self, dst: u16, head: Value, args: &[Value], tail: bool) -> Result<()> {
        if args.len() > u8::MAX as usize {
            return Err(syntax("too many call arguments"));
        }
        let mark = self.func().next_register;
        let callee = self.region_base(dst)?;
        self.compile_expr_into(head, callee)?;
        for arg in args {
            self.compile_expr(*arg)?;
        }
        if tail {
            self.emit(OpCode::TailCall, callee as u8, args.len() as u8, 0);
        } else {
            self.emit(OpCode::Call, callee as u8, args.len() as u8, 1);
            if callee != dst {
                self.emit(OpCode::Move, dst as u8, callee as u8, 0);
            }
        }
        self.free_to(mark);
        Ok(())
    }

    fn compile_quote(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() != 1 {
            return Err(syntax("quote expects exactly one argument"));
        }
        self.load_constant(dst, args[0]);
        Ok(())
    }

    fn compile_do(&mut self, dst: u16, args: &[Value], tail: bool) -> Result<()> {
        let Some((last, init)) = args.split_last() else {
            self.emit(OpCode::LoadNil, dst as u8, 0, 0);
            return Ok(());
        };
        for form in init {
            self.compile_expr_into(*form, dst)?;
        }
        if tail {
            self.compile_tail_into(*last, dst)
        } else {
            self.compile_expr_into(*last, dst)
        }
    }

    fn compile_if(&mut self, dst: u16, args: &[Value], tail: bool) -> Result<()> {
        if args.len() < 2 || args.len() > 3 {
            return Err(syntax(
                "if expects a condition, a then form, and an optional else form",
            ));
        }
        self.compile_expr_into(args[0], dst)?;
        let else_jump = self.emit_jump(OpCode::JmpIfNot, dst as u8);
        self.compile_branch(args[1], dst, tail)?;
        let end_jump = self.emit_jump(OpCode::Jmp, 0);
        self.patch_jump(else_jump);
        if args.len() == 3 {
            self.compile_branch(args[2], dst, tail)?;
        } else {
            self.emit(OpCode::LoadNil, dst as u8, 0, 0);
        }
        self.patch_jump(end_jump);
        Ok(())
    }

    fn compile_branch(&mut self, form: Value, dst: u16, tail: bool) -> Result<()> {
        if tail {
            self.compile_tail_into(form, dst)
        } else {
            self.compile_expr_into(form, dst)
        }
    }

    fn compile_while(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.is_empty() {
            return Err(syntax("while expects a condition"));
        }
        let loop_start = self.func().code.len();
        self.compile_expr_into(args[0], dst)?;
        let exit_jump = self.emit_jump(OpCode::JmpIfNot, dst as u8);
        for form in &args[1..] {
            self.compile_expr_into(*form, dst)?;
        }
        let back_jump = self.emit_jump(OpCode::Jmp, 0);
        self.patch_jump_to(back_jump, loop_start);
        self.patch_jump(exit_jump);
        self.emit(OpCode::LoadNil, dst as u8, 0, 0);
        Ok(())
    }

    fn compile_not(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() != 1 {
            return Err(syntax("not expects exactly one argument"));
        }
        self.compile_expr_into(args[0], dst)?;
        self.emit(OpCode::Not, dst as u8, dst as u8, 0);
        Ok(())
    }

    fn compile_arith(&mut self, dst: u16, op: OpCode, args: &[Value]) -> Result<()> {
        match args.len() {
            0 => match op {
                OpCode::Add => self.load_constant(dst, Value::int(0)),
                OpCode::Mul => self.load_constant(dst, Value::int(1)),
                _ => {
                    return Err(syntax(format!(
                        "{} expects at least one argument",
                        op.name()
                    )))
                }
            },
            1 => match op {
                OpCode::Sub => {
                    self.compile_expr_into(args[0], dst)?;
                    self.emit(OpCode::Neg, dst as u8, dst as u8, 0);
                }
                OpCode::Add | OpCode::Mul => self.compile_expr_into(args[0], dst)?,
                _ => {
                    return Err(syntax(format!(
                        "{} expects at least two arguments",
                        op.name()
                    )));
                }
            },
            _ => {
                self.compile_expr_into(args[0], dst)?;
                let mark = self.func().next_register;
                for arg in &args[1..] {
                    let rhs = self.compile_expr(*arg)?;
                    self.emit(op, dst as u8, dst as u8, rhs as u8);
                    self.free_to(mark);
                }
            }
        }
        Ok(())
    }

    fn compile_eq(&mut self, dst: u16, args: &[Value], negate: bool) -> Result<()> {
        if args.len() < 2 {
            self.emit(OpCode::LoadBool, dst as u8, u8::from(!negate), 0);
            return Ok(());
        }
        self.compile_expr_into(args[0], dst)?;
        let mut fail_jumps = Vec::new();
        for arg in &args[1..] {
            let mark = self.func().next_register;
            let rhs = self.compile_expr(*arg)?;
            let cmp = self.reserve()?;
            self.emit(OpCode::Eq, cmp as u8, dst as u8, rhs as u8);
            fail_jumps.push(self.emit_jump(OpCode::JmpIfNot, cmp as u8));
            self.free_to(mark);
        }
        self.emit(OpCode::LoadBool, dst as u8, u8::from(!negate), 0);
        let end_jump = self.emit_jump(OpCode::Jmp, 0);
        let false_label = self.func().code.len();
        for jump in fail_jumps {
            self.patch_jump_to(jump, false_label);
        }
        self.emit(OpCode::LoadBool, dst as u8, u8::from(negate), 0);
        self.patch_jump(end_jump);
        Ok(())
    }

    fn compile_compare(&mut self, dst: u16, op: OpCode, args: &[Value]) -> Result<()> {
        if args.len() != 2 {
            return Err(syntax(format!(
                "{} expects exactly two arguments",
                op.name()
            )));
        }
        self.compile_expr_into(args[0], dst)?;
        let mark = self.func().next_register;
        let rhs = self.compile_expr(args[1])?;
        self.emit(op, dst as u8, dst as u8, rhs as u8);
        self.free_to(mark);
        Ok(())
    }

    fn compile_vector(&mut self, dst: u16, items: &[Value]) -> Result<()> {
        if items.len() > u8::MAX as usize {
            return Err(syntax("vector literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for item in items {
            self.compile_expr(*item)?;
        }
        self.emit(OpCode::NewVector, base as u8, items.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn compile_tuple(&mut self, dst: u16, items: &[Value]) -> Result<()> {
        if items.len() > u8::MAX as usize {
            return Err(syntax("tuple literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for item in items {
            self.compile_expr(*item)?;
        }
        self.emit(OpCode::NewTuple, base as u8, items.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn compile_map(&mut self, dst: u16, entries: &[(Value, Value)]) -> Result<()> {
        if entries.len() > u8::MAX as usize {
            return Err(syntax("map literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for (key, value) in entries {
            self.compile_expr(*key)?;
            self.compile_expr(*value)?;
        }
        self.emit(OpCode::NewMap, base as u8, entries.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn compile_struct(&mut self, dst: u16, entries: &[(Value, Value)]) -> Result<()> {
        if entries.len() > u8::MAX as usize {
            return Err(syntax("struct literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for (key, value) in entries {
            self.compile_expr(*key)?;
            self.compile_expr(*value)?;
        }
        self.emit(OpCode::NewStruct, base as u8, entries.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Patterns (P6/P11)
    // ------------------------------------------------------------------

    /// Bind `pattern` against the value in `value_reg`. A top-level symbol
    /// binds directly to `value_reg` with no copy. `targets` maps names to
    /// pre-allocated registers (used by `or`); `None` allocates fresh locals.
    fn bind_pattern(
        &mut self,
        pattern: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        if let Some((namespace, name)) = self.vm.symbol_parts(pattern) {
            if namespace.is_some() {
                return Err(syntax("binding names must be unqualified"));
            }
            let name = name.to_string();
            if let Some(register) = targets.and_then(|map| map.get(name.as_str()).copied()) {
                if register != value_reg {
                    self.emit(OpCode::Move, register as u8, value_reg as u8, 0);
                }
                return Ok(());
            }
            self.func_mut().locals.push(Local {
                name: name.into(),
                register: value_reg,
            });
            return Ok(());
        }
        self.compile_pattern(pattern, value_reg, failures, targets)
    }

    fn compile_pattern(
        &mut self,
        pattern: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        let Value::Ref(id) = pattern else {
            return self.compile_literal_pattern(pattern, value_reg, failures);
        };
        if let Some((namespace, name)) = self.vm.symbol_parts(pattern) {
            if namespace.is_some() {
                return Err(syntax("binding names must be unqualified"));
            }
            let name = name.to_string();
            if let Some(register) = targets.and_then(|map| map.get(name.as_str()).copied()) {
                if register != value_reg {
                    self.emit(OpCode::Move, register as u8, value_reg as u8, 0);
                }
                return Ok(());
            }
            let register = self.reserve()?;
            self.emit(OpCode::Move, register as u8, value_reg as u8, 0);
            self.func_mut().locals.push(Local {
                name: name.into(),
                register,
            });
            return Ok(());
        }
        if let Some(items) = self.vm.vector_items(id) {
            return self.compile_vector_pattern(&items, value_reg, failures, targets);
        }
        if self.vm.map_entries(id).is_some() {
            return self.compile_map_pattern(id, value_reg, failures, targets);
        }
        if let Some(items) = self.vm.list_to_vec(pattern) {
            return self.compile_list_pattern(&items, value_reg, failures, targets);
        }
        self.compile_literal_pattern(pattern, value_reg, failures)
    }

    fn compile_literal_pattern(
        &mut self,
        pattern: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
    ) -> Result<()> {
        let literal = self.reserve()?;
        self.load_constant(literal, pattern);
        let check = self.reserve()?;
        self.emit(OpCode::Eq, check as u8, value_reg as u8, literal as u8);
        failures.push(self.emit_jump(OpCode::JmpIfNot, check as u8));
        Ok(())
    }

    fn compile_vector_pattern(
        &mut self,
        items: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        let (required, optionals, rest) = self.parse_sequence_pattern(items)?;

        let length = self.reserve()?;
        self.emit(OpCode::Len, length as u8, value_reg as u8, 0);

        if !required.is_empty() {
            let minimum = self.reserve()?;
            self.load_constant(minimum, Value::int(required.len() as i64));
            let check = self.reserve()?;
            self.emit(OpCode::Lt, check as u8, length as u8, minimum as u8);
            failures.push(self.emit_jump(OpCode::JmpIf, check as u8));
        }

        for (index, pattern) in required.iter().enumerate() {
            let element = self.element_register(value_reg, index)?;
            self.bind_pattern(*pattern, element, failures, targets)?;
        }

        for (offset, optional) in optionals.iter().enumerate() {
            let index = required.len() + offset;
            let element = self.reserve()?;
            let flag = match optional.flag {
                Some(flag_symbol) => {
                    let name = self
                        .vm
                        .unqualified_symbol_name(flag_symbol)
                        .map(str::to_string)
                        .ok_or_else(|| {
                            syntax("&opt presence flag must be an unqualified symbol")
                        })?;
                    Some(self.bind_name_register(&name, targets)?)
                }
                None => None,
            };
            let threshold = self.reserve()?;
            self.load_constant(threshold, Value::int((index + 1) as i64));
            let check = self.reserve()?;
            self.emit(OpCode::Lt, check as u8, length as u8, threshold as u8);
            let use_default = self.emit_jump(OpCode::JmpIf, check as u8);
            let index_reg = self.reserve()?;
            self.load_constant(index_reg, Value::int(index as i64));
            self.emit(
                OpCode::Elem,
                element as u8,
                value_reg as u8,
                index_reg as u8,
            );
            if let Some(flag) = flag {
                self.emit(OpCode::LoadBool, flag as u8, 1, 0);
            }
            let have_value = self.emit_jump(OpCode::Jmp, 0);
            self.patch_jump(use_default);
            self.compile_expr_into(optional.default, element)?;
            if let Some(flag) = flag {
                self.emit(OpCode::LoadBool, flag as u8, 0, 0);
            }
            self.patch_jump(have_value);
            self.bind_pattern(optional.pattern, element, failures, targets)?;
        }

        if let Some(rest_pattern) = rest {
            let index = required.len() + optionals.len();
            let rest_reg = self.rest_register(value_reg, index)?;
            self.bind_pattern(rest_pattern, rest_reg, failures, targets)?;
        }

        Ok(())
    }

    fn compile_map_pattern(
        &mut self,
        id: ObjId,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        let entries = self.vm.map_entries(id).expect("map entries");
        let associative = self.reserve()?;
        self.emit_native_call(associative, "associative?", &[value_reg])?;
        failures.push(self.emit_jump(OpCode::JmpIfNot, associative as u8));
        for (pattern, key) in &entries {
            if self.vm.unqualified_keyword_name(*pattern) == Some("keys") {
                self.compile_keys_pattern(*key, value_reg, failures, targets)?;
            } else {
                let key_reg = self.constant_register(*key)?;
                let value = self.reserve()?;
                self.emit_native_call(value, "get", &[value_reg, key_reg])?;
                self.bind_pattern(*pattern, value, failures, targets)?;
            }
        }
        Ok(())
    }

    fn compile_keys_pattern(
        &mut self,
        items_value: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        let items = match items_value {
            Value::Nil => Vec::new(),
            Value::Ref(id) => self
                .vm
                .vector_items(id)
                .ok_or_else(|| syntax(":keys expects a vector"))?,
            _ => return Err(syntax(":keys expects a vector")),
        };
        for item in items {
            let (name, default) =
                if let Some(name) = self.vm.unqualified_symbol_name(item).map(str::to_string) {
                    (name, None)
                } else if let Some(pair) = self.vm.list_to_vec(item) {
                    if pair.len() != 2 {
                        return Err(syntax(":keys entry must be sym or (sym default)"));
                    }
                    let name = self
                        .vm
                        .unqualified_symbol_name(pair[0])
                        .map(str::to_string)
                        .ok_or_else(|| syntax(":keys entry name must be an unqualified symbol"))?;
                    (name, Some(pair[1]))
                } else {
                    return Err(syntax(":keys entry must be sym or (sym default)"));
                };
            let key = self.vm.alloc_keyword(&name);
            let key_reg = self.constant_register(key)?;
            let present = self.reserve()?;
            self.emit_native_call(present, "key-present?", &[value_reg, key_reg])?;
            let use_default = self.emit_jump(OpCode::JmpIfNot, present as u8);
            let value = self.reserve()?;
            self.emit_native_call(value, "get", &[value_reg, key_reg])?;
            let have_value = self.emit_jump(OpCode::Jmp, 0);
            self.patch_jump(use_default);
            match default {
                Some(default) => self.compile_expr_into(default, value)?,
                None => {
                    self.emit(OpCode::LoadNil, value as u8, 0, 0);
                }
            }
            self.patch_jump(have_value);
            let symbol = self.vm.alloc_symbol(&name);
            self.bind_pattern(symbol, value, failures, targets)?;
        }
        Ok(())
    }

    fn compile_list_pattern(
        &mut self,
        items: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        if items.is_empty() {
            return Err(syntax("empty list is not a pattern"));
        }
        if let Some(name) = self.vm.unqualified_symbol_name(items[0]) {
            match name {
                "quote" => {
                    if items.len() != 2 {
                        return Err(syntax("quote pattern expects exactly one argument"));
                    }
                    return self.compile_literal_pattern(items[1], value_reg, failures);
                }
                "quasiquote" => {
                    if items.len() != 2 {
                        return Err(syntax("quasiquote pattern expects exactly one argument"));
                    }
                    return self.compile_quasiquote_pattern(items[1], value_reg, failures, targets);
                }
                "cons" => {
                    return self.compile_cons_pattern(&items[1..], value_reg, failures, targets)
                }
                "and" => {
                    return self.compile_and_pattern(&items[1..], value_reg, failures, targets)
                }
                "or" => return self.compile_or_pattern(&items[1..], value_reg, failures, targets),
                "pred" => return self.compile_pred_pattern(items, value_reg, failures),
                "guard" => return self.compile_guard_pattern(items, failures),
                _ => {}
            }
        }
        if items.len() == 2 {
            return self
                .compile_type_head_pattern(items[0], items[1], value_reg, failures, targets);
        }
        Err(syntax("invalid pattern (unsupported list head)"))
    }

    fn compile_type_head_pattern(
        &mut self,
        head: Value,
        pattern: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        let type_reg = self.reserve()?;
        self.compile_expr_into(head, type_reg)?;
        let check = self.reserve()?;
        self.emit(OpCode::Isa, check as u8, value_reg as u8, type_reg as u8);
        failures.push(self.emit_jump(OpCode::JmpIfNot, check as u8));
        self.bind_pattern(pattern, value_reg, failures, targets)
    }

    fn compile_cons_pattern(
        &mut self,
        patterns: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        if patterns.is_empty() {
            return Err(syntax("cons pattern needs at least one sub-pattern"));
        }
        let cons_symbol = self.vm.alloc_symbol("Cons");
        let type_reg = self.constant_register(cons_symbol)?;
        let check = self.reserve()?;
        self.emit(OpCode::Isa, check as u8, value_reg as u8, type_reg as u8);
        failures.push(self.emit_jump(OpCode::JmpIfNot, check as u8));
        let mut current = value_reg;
        for pattern in &patterns[..patterns.len() - 1] {
            let car = self.element_register(current, 0)?;
            self.bind_pattern(*pattern, car, failures, targets)?;
            current = self.rest_register(current, 1)?;
        }
        self.bind_pattern(patterns[patterns.len() - 1], current, failures, targets)
    }

    fn compile_and_pattern(
        &mut self,
        patterns: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        for pattern in patterns {
            self.compile_pattern(*pattern, value_reg, failures, targets)?;
        }
        Ok(())
    }

    fn compile_or_pattern(
        &mut self,
        branches: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
        _targets: BindTargets,
    ) -> Result<()> {
        if branches.is_empty() {
            return Err(syntax("or pattern needs at least one branch"));
        }
        // Pre-allocate one register per name across all branches so a
        // successful branch's bindings are visible to the enclosing scope.
        let mut names: Vec<String> = Vec::new();
        for branch in branches {
            self.collect_pattern_names(*branch, &mut names);
        }
        let mut map: HashMap<Box<str>, u16> = HashMap::new();
        for name in &names {
            let register = self.reserve()?;
            self.emit(OpCode::LoadNil, register as u8, 0, 0);
            self.func_mut().locals.push(Local {
                name: name.as_str().into(),
                register,
            });
            map.insert(name.as_str().into(), register);
        }
        let mut end_jumps = Vec::new();
        for (index, branch) in branches.iter().enumerate() {
            let mark = self.func().next_register;
            let mut branch_failures = Vec::new();
            self.compile_pattern(*branch, value_reg, &mut branch_failures, Some(&map))?;
            self.free_to(mark);
            if index + 1 < branches.len() {
                end_jumps.push(self.emit_jump(OpCode::Jmp, 0));
                let next = self.func().code.len();
                for failure in branch_failures {
                    self.patch_jump_to(failure, next);
                }
            } else {
                failures.extend(branch_failures);
            }
        }
        for jump in end_jumps {
            self.patch_jump(jump);
        }
        Ok(())
    }

    fn compile_pred_pattern(
        &mut self,
        items: &[Value],
        value_reg: u16,
        failures: &mut Vec<usize>,
    ) -> Result<()> {
        if items.len() != 2 {
            return Err(syntax("pred expects a predicate expression"));
        }
        let predicate = self.reserve()?;
        self.compile_expr_into(items[1], predicate)?;
        let result = self.reserve()?;
        self.emit_call_regs(result, predicate, &[value_reg])?;
        failures.push(self.emit_jump(OpCode::JmpIfNot, result as u8));
        Ok(())
    }

    fn compile_guard_pattern(&mut self, items: &[Value], failures: &mut Vec<usize>) -> Result<()> {
        if items.len() != 2 {
            return Err(syntax("guard expects an expression"));
        }
        let result = self.reserve()?;
        self.compile_expr_into(items[1], result)?;
        failures.push(self.emit_jump(OpCode::JmpIfNot, result as u8));
        Ok(())
    }

    fn compile_quasiquote_pattern(
        &mut self,
        template: Value,
        value_reg: u16,
        failures: &mut Vec<usize>,
        targets: BindTargets,
    ) -> Result<()> {
        if let Some((head, inner)) = self.unquote_form(template) {
            match head {
                "unquote" => return self.bind_pattern(inner, value_reg, failures, targets),
                "unquote-splicing" => {
                    return Err(syntax(
                        "unquote-splicing is only valid inside a quasiquoted sequence",
                    ))
                }
                _ => {}
            }
        }
        let elements = match template {
            Value::Ref(id) => {
                if let Some(items) = self.vm.vector_items(id) {
                    items
                } else if let Some(items) = self.vm.list_to_vec(template) {
                    items
                } else {
                    return Err(syntax("quasiquote pattern must be a sequence"));
                }
            }
            _ => return Err(syntax("quasiquote pattern must be a sequence")),
        };
        let mut splice = None;
        for (index, element) in elements.iter().enumerate() {
            if let Some((head, inner)) = self.unquote_form(*element) {
                if head == "unquote-splicing" {
                    splice = Some((index, inner));
                    break;
                }
            }
        }
        let required = splice.map(|(index, _)| index).unwrap_or(elements.len());
        let length = self.reserve()?;
        self.emit(OpCode::Len, length as u8, value_reg as u8, 0);
        let minimum = self.reserve()?;
        self.load_constant(minimum, Value::int(required as i64));
        let check = self.reserve()?;
        self.emit(OpCode::Lt, check as u8, length as u8, minimum as u8);
        failures.push(self.emit_jump(OpCode::JmpIf, check as u8));
        for (index, source) in elements.iter().take(required).enumerate() {
            let element = self.element_register(value_reg, index)?;
            if let Some((head, inner)) = self.unquote_form(*source) {
                if head == "unquote" {
                    self.bind_pattern(inner, element, failures, targets)?;
                    continue;
                }
            }
            self.compile_literal_pattern(*source, element, failures)?;
        }
        if let Some((index, inner)) = splice {
            let rest = self.rest_register(value_reg, index)?;
            self.bind_pattern(inner, rest, failures, targets)?;
        }
        Ok(())
    }

    fn unquote_form(&self, value: Value) -> Option<(&'static str, Value)> {
        let items = self.vm.list_to_vec(value)?;
        if items.len() != 2 {
            return None;
        }
        match self.vm.unqualified_symbol_name(items[0])? {
            "unquote" => Some(("unquote", items[1])),
            "unquote-splicing" => Some(("unquote-splicing", items[1])),
            "quasiquote" => Some(("quasiquote", items[1])),
            _ => None,
        }
    }

    /// Collect every name a pattern binds (used to pre-allocate `or` targets).
    fn collect_pattern_names(&self, pattern: Value, out: &mut Vec<String>) {
        if let Some(name) = self.vm.unqualified_symbol_name(pattern) {
            if !out.iter().any(|existing| existing == name) {
                out.push(name.to_string());
            }
            return;
        }
        let Value::Ref(id) = pattern else {
            return;
        };
        if let Some(items) = self.vm.vector_items(id) {
            for item in &items {
                if matches!(
                    self.vm.unqualified_symbol_name(*item),
                    Some("&") | Some("&opt")
                ) {
                    continue;
                }
                self.collect_pattern_names(*item, out);
            }
            return;
        }
        if let Some(entries) = self.vm.map_entries(id) {
            for (sub, key) in &entries {
                if self.vm.unqualified_keyword_name(*sub) == Some("keys") {
                    if let Value::Ref(key_id) = key {
                        if let Some(items) = self.vm.vector_items(*key_id) {
                            for item in items {
                                if let Some(name) = self.vm.unqualified_symbol_name(item) {
                                    if !out.iter().any(|existing| existing == name) {
                                        out.push(name.to_string());
                                    }
                                } else if let Some(pair) = self.vm.list_to_vec(item) {
                                    if let Some(name) = pair
                                        .first()
                                        .and_then(|sym| self.vm.unqualified_symbol_name(*sym))
                                    {
                                        if !out.iter().any(|existing| existing == name) {
                                            out.push(name.to_string());
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    self.collect_pattern_names(*sub, out);
                }
            }
            return;
        }
        if let Some(items) = self.vm.list_to_vec(pattern) {
            if items.is_empty() {
                return;
            }
            if let Some(head) = self.vm.unqualified_symbol_name(items[0]) {
                match head {
                    "quote" | "pred" | "guard" => {}
                    "quasiquote" => {
                        if let Some(inner) = items.get(1) {
                            self.collect_quasiquote_names(*inner, out);
                        }
                    }
                    "cons" | "and" | "or" => {
                        for item in &items[1..] {
                            self.collect_pattern_names(*item, out);
                        }
                    }
                    _ => {
                        if items.len() == 2 {
                            self.collect_pattern_names(items[1], out);
                        }
                    }
                }
            }
        }
    }

    fn collect_quasiquote_names(&self, template: Value, out: &mut Vec<String>) {
        if let Some((head, inner)) = self.unquote_form(template) {
            if head == "unquote" || head == "unquote-splicing" {
                self.collect_pattern_names(inner, out);
                return;
            }
        }
        if let Value::Ref(id) = template {
            let items = self
                .vm
                .vector_items(id)
                .or_else(|| self.vm.list_to_vec(template));
            if let Some(items) = items {
                for item in items {
                    self.collect_quasiquote_names(item, out);
                }
            }
        }
    }

    /// Reserve (or reuse) the register for a name bound by a pattern.
    fn bind_name_register(&mut self, name: &str, targets: BindTargets) -> Result<u16> {
        if let Some(register) = targets.and_then(|map| map.get(name).copied()) {
            return Ok(register);
        }
        let register = self.reserve()?;
        self.func_mut().locals.push(Local {
            name: name.into(),
            register,
        });
        Ok(register)
    }

    fn constant_register(&mut self, value: Value) -> Result<u16> {
        let register = self.reserve()?;
        self.load_constant(register, value);
        Ok(register)
    }

    fn element_register(&mut self, value_reg: u16, index: usize) -> Result<u16> {
        let index_reg = self.constant_register(Value::int(index as i64))?;
        let element = self.reserve()?;
        self.emit(
            OpCode::Elem,
            element as u8,
            value_reg as u8,
            index_reg as u8,
        );
        Ok(element)
    }

    fn rest_register(&mut self, value_reg: u16, index: usize) -> Result<u16> {
        let index_reg = self.constant_register(Value::int(index as i64))?;
        let rest = self.reserve()?;
        self.emit(OpCode::Rest, rest as u8, value_reg as u8, index_reg as u8);
        Ok(rest)
    }

    /// Emit a call to a core native by name with register arguments.
    fn emit_native_call(&mut self, dst: u16, name: &str, args: &[u16]) -> Result<()> {
        let var = self
            .vm
            .resolve_var_in(self.current_ns, name)
            .ok_or_else(|| syntax(format!("unbound native: {name}")))?;
        let mark = self.func().next_register;
        let callee = self.reserve()?;
        let index = self.add_constant(Value::object(var));
        self.emit(
            OpCode::GetVar,
            callee as u8,
            (index & 0xFF) as u8,
            (index >> 8) as u8,
        );
        for arg in args {
            let register = self.reserve()?;
            self.emit(OpCode::Move, register as u8, *arg as u8, 0);
        }
        self.emit(OpCode::Call, callee as u8, args.len() as u8, 1);
        if callee != dst {
            self.emit(OpCode::Move, dst as u8, callee as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    /// Emit a call to a function already in `callee_reg` with register args.
    fn emit_call_regs(&mut self, dst: u16, callee_reg: u16, args: &[u16]) -> Result<()> {
        let mark = self.func().next_register;
        let callee = self.reserve()?;
        self.emit(OpCode::Move, callee as u8, callee_reg as u8, 0);
        for arg in args {
            let register = self.reserve()?;
            self.emit(OpCode::Move, register as u8, *arg as u8, 0);
        }
        self.emit(OpCode::Call, callee as u8, args.len() as u8, 1);
        if callee != dst {
            self.emit(OpCode::Move, dst as u8, callee as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn parse_sequence_pattern(
        &self,
        items: &[Value],
    ) -> Result<(Vec<Value>, Vec<OptionalPattern>, Option<Value>)> {
        let mut required = Vec::new();
        let mut optionals = Vec::new();
        let mut rest = None;
        let mut index = 0;
        while index < items.len() {
            let item = items[index];
            if let Some(name) = self.vm.unqualified_symbol_name(item) {
                if name == "&opt" {
                    index += 1;
                    while index < items.len() {
                        if let Some(next) = self.vm.unqualified_symbol_name(items[index]) {
                            if next == "&" {
                                break;
                            }
                        }
                        optionals.push(self.parse_optional(items[index])?);
                        index += 1;
                    }
                    if optionals.is_empty() {
                        return Err(syntax("&opt must be followed by at least one parameter"));
                    }
                    continue;
                }
                if name == "&" {
                    index += 1;
                    if index + 1 != items.len() {
                        return Err(syntax("& takes a single rest pattern"));
                    }
                    rest = Some(items[index]);
                    index += 1;
                    continue;
                }
            }
            if !optionals.is_empty() {
                return Err(syntax("required patterns cannot follow &opt"));
            }
            required.push(item);
            index += 1;
        }
        Ok((required, optionals, rest))
    }

    fn parse_optional(&self, item: Value) -> Result<OptionalPattern> {
        if self.vm.unqualified_symbol_name(item).is_some() {
            return Ok(OptionalPattern {
                pattern: item,
                default: Value::NIL,
                flag: None,
            });
        }
        if let Some(parts) = self.vm.list_to_vec(item) {
            if parts.len() == 2 || parts.len() == 3 {
                let flag = parts.get(2).copied();
                if let Some(flag) = flag {
                    if self.vm.unqualified_symbol_name(flag).is_none() {
                        return Err(syntax("&opt presence flag must be an unqualified symbol"));
                    }
                }
                return Ok(OptionalPattern {
                    pattern: parts[0],
                    default: parts[1],
                    flag,
                });
            }
        }
        Err(syntax(
            "&opt entries must be a symbol or (pattern default [flag])",
        ))
    }

    fn emit_failure_abort(&mut self, failures: Vec<usize>) {
        if failures.is_empty() {
            return;
        }
        let skip = self.emit_jump(OpCode::Jmp, 0);
        let fail_label = self.func().code.len();
        for failure in failures {
            self.patch_jump_to(failure, fail_label);
        }
        self.emit(OpCode::BindFail, 0, 0, 0);
        self.patch_jump(skip);
    }

    // ------------------------------------------------------------------
    // Binding and definitions
    // ------------------------------------------------------------------

    fn compile_let(&mut self, dst: u16, args: &[Value], tail: bool) -> Result<()> {
        let Some(bindings_value) = args.first() else {
            return Err(syntax("let requires a binding vector"));
        };
        let bindings = match bindings_value {
            Value::Nil => Vec::new(),
            Value::Ref(id) => self
                .vm
                .vector_items(*id)
                .ok_or_else(|| syntax("let bindings must be a vector"))?,
            _ => return Err(syntax("let bindings must be a vector")),
        };
        if bindings.len() % 2 != 0 {
            return Err(syntax("let bindings must come in name/value pairs"));
        }

        let mark = self.func().next_register;
        let local_base = self.func().locals.len();
        let mut index = 0;
        while index < bindings.len() {
            let register = self.reserve()?;
            self.compile_expr_into(bindings[index + 1], register)?;
            let mut failures = Vec::new();
            self.bind_pattern(bindings[index], register, &mut failures, None)?;
            self.emit_failure_abort(failures);
            index += 2;
        }

        let body = &args[1..];
        if let Some((last, init)) = body.split_last() {
            for form in init {
                self.compile_expr_into(*form, dst)?;
            }
            self.compile_branch(*last, dst, tail)?;
        } else {
            self.emit(OpCode::LoadNil, dst as u8, 0, 0);
        }

        self.emit(OpCode::Close, mark as u8, 0, 0);
        self.func_mut().locals.truncate(local_base);
        self.free_to(mark);
        Ok(())
    }

    fn compile_if_let(&mut self, dst: u16, args: &[Value], tail: bool) -> Result<()> {
        let (bindings, then_form, else_form) = self.parse_binding_form("if-let", args)?;
        let local_base = self.func().locals.len();
        let mut else_jumps = Vec::new();
        let mut failures = Vec::new();
        let mut index = 0;
        while index < bindings.len() {
            let register = self.reserve()?;
            self.compile_expr_into(bindings[index + 1], register)?;
            else_jumps.push(self.emit_jump(OpCode::JmpIfNot, register as u8));
            self.bind_pattern(bindings[index], register, &mut failures, None)?;
            index += 2;
        }

        self.compile_branch(then_form, dst, tail)?;
        self.func_mut().locals.truncate(local_base);
        let end_jump = self.emit_jump(OpCode::Jmp, 0);
        let else_label = self.func().code.len();
        for jump in else_jumps {
            self.patch_jump_to(jump, else_label);
        }
        match else_form {
            Some(form) => self.compile_branch(form, dst, tail)?,
            None => {
                self.emit(OpCode::LoadNil, dst as u8, 0, 0);
            }
        }
        self.patch_jump(end_jump);
        self.emit_failure_abort(failures);
        Ok(())
    }

    fn compile_if_match(&mut self, dst: u16, args: &[Value], tail: bool) -> Result<()> {
        let (bindings, then_form, else_form) = self.parse_binding_form("if-match", args)?;
        let local_base = self.func().locals.len();
        let mut failures = Vec::new();
        let mut index = 0;
        while index < bindings.len() {
            let register = self.reserve()?;
            self.compile_expr_into(bindings[index + 1], register)?;
            self.bind_pattern(bindings[index], register, &mut failures, None)?;
            index += 2;
        }

        self.compile_branch(then_form, dst, tail)?;
        self.func_mut().locals.truncate(local_base);
        let end_jump = self.emit_jump(OpCode::Jmp, 0);
        let else_label = self.func().code.len();
        for failure in failures {
            self.patch_jump_to(failure, else_label);
        }
        match else_form {
            Some(form) => self.compile_branch(form, dst, tail)?,
            None => {
                self.emit(OpCode::LoadNil, dst as u8, 0, 0);
            }
        }
        self.patch_jump(end_jump);
        Ok(())
    }

    fn parse_binding_form(
        &self,
        name: &str,
        args: &[Value],
    ) -> Result<(Vec<Value>, Value, Option<Value>)> {
        if args.len() < 2 || args.len() > 3 {
            return Err(syntax(format!(
                "{name} expects a binding vector, a then form, and an optional else form"
            )));
        }
        let bindings = match args[0] {
            Value::Nil => Vec::new(),
            Value::Ref(id) => self
                .vm
                .vector_items(id)
                .ok_or_else(|| syntax(format!("{name} bindings must be a vector")))?,
            _ => return Err(syntax(format!("{name} bindings must be a vector"))),
        };
        if bindings.len() % 2 != 0 {
            return Err(syntax(format!(
                "{name} bindings must come in pattern/value pairs"
            )));
        }
        Ok((bindings, args[1], args.get(2).copied()))
    }

    fn compile_def(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() != 2 {
            return Err(syntax("def expects a name and a value"));
        }
        if self.vm.symbol_parts(args[0]).is_some() {
            let name = self.definition_name(args[0])?;
            let var = self.vm.ensure_var(self.current_ns, &name);
            self.compile_expr_into(args[1], dst)?;
            let index = self.add_constant(Value::object(var));
            self.emit(
                OpCode::SetVar,
                dst as u8,
                (index & 0xFF) as u8,
                (index >> 8) as u8,
            );
            return Ok(());
        }
        // Pattern definition: bind the pattern into locals, then define each
        // bound name as a Var in the current namespace.
        let mark = self.func().next_register;
        let local_base = self.func().locals.len();
        let register = self.reserve()?;
        self.compile_expr_into(args[1], register)?;
        let mut failures = Vec::new();
        self.bind_pattern(args[0], register, &mut failures, None)?;
        self.emit_failure_abort(failures);
        let bindings: Vec<(Box<str>, u16)> = self.func().locals[local_base..]
            .iter()
            .map(|local| (local.name.clone(), local.register))
            .collect();
        for (name, register) in bindings {
            let var = self.vm.ensure_var(self.current_ns, &name);
            let index = self.add_constant(Value::object(var));
            self.emit(
                OpCode::SetVar,
                register as u8,
                (index & 0xFF) as u8,
                (index >> 8) as u8,
            );
        }
        self.emit(OpCode::Move, dst as u8, register as u8, 0);
        self.func_mut().locals.truncate(local_base);
        self.free_to(mark);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Mutation (P8)
    // ------------------------------------------------------------------

    fn compile_set(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() != 2 {
            return Err(syntax("set! expects a target and a value"));
        }
        let target = args[0];
        if let Some((namespace, name)) = self.vm.symbol_parts(target) {
            let namespace = namespace.map(str::to_string);
            let name = name.to_string();
            let reference = self.resolve_name(namespace.as_deref(), &name)?;
            self.compile_expr_into(args[1], dst)?;
            match reference {
                NameRef::Local(register) => {
                    if register != dst {
                        self.emit(OpCode::Move, register as u8, dst as u8, 0);
                    }
                }
                NameRef::Upvalue(index) => {
                    self.emit(OpCode::SetUpval, dst as u8, index as u8, 0);
                }
                NameRef::Var(var) => {
                    let index = self.add_constant(Value::object(var));
                    self.emit(
                        OpCode::SetVar,
                        dst as u8,
                        (index & 0xFF) as u8,
                        (index >> 8) as u8,
                    );
                }
            }
            return Ok(());
        }
        let form = self.build_call_form("set-ref!", &[target, args[1]]);
        self.compile_expr_into(form, dst)
    }

    // ------------------------------------------------------------------
    // Exceptions and control flow (P12)
    // ------------------------------------------------------------------

    /// `(return)` / `(return value)`: evaluate the value into the reserved
    /// return slot, run every enclosing `finally` (innermost first), then
    /// return.
    fn compile_return(&mut self, _dst: u16, args: &[Value]) -> Result<()> {
        if args.len() > 1 {
            return Err(syntax("return expects at most one value"));
        }
        let slot = self.func().return_slot;
        match args.first() {
            Some(value) => self.compile_expr_into(*value, slot)?,
            None => {
                self.emit(OpCode::LoadNil, slot as u8, 0, 0);
            }
        }
        let active: Vec<usize> = self.func().active_finallys.clone();
        for &index in &active {
            let pending = self.func().finallys[index].pending_reg;
            self.emit(OpCode::LoadI, pending as u8, 1, 0);
        }
        if let Some(&innermost) = active.last() {
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[innermost].return_jumps.push(jump);
        } else {
            self.emit(OpCode::Return, slot as u8, 1, 0);
        }
        Ok(())
    }

    /// `(try body... (catch pattern handler...)* (finally body...)?)`.
    fn compile_try(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        let mut body: Vec<Value> = Vec::new();
        let mut catches: Vec<(Value, Vec<Value>)> = Vec::new();
        let mut finally: Option<Vec<Value>> = None;
        let mut in_clauses = false;
        for form in args {
            match self.try_clause_kind(*form) {
                Some("catch") => {
                    if finally.is_some() {
                        return Err(syntax("catch clauses must precede finally"));
                    }
                    let items = self.vm.list_to_vec(*form).expect("clause is a list");
                    if items.len() < 2 {
                        return Err(syntax("catch expects a pattern"));
                    }
                    in_clauses = true;
                    catches.push((items[1], items[2..].to_vec()));
                }
                Some("finally") => {
                    if finally.is_some() {
                        return Err(syntax("try accepts at most one finally clause"));
                    }
                    let items = self.vm.list_to_vec(*form).expect("clause is a list");
                    in_clauses = true;
                    finally = Some(items[1..].to_vec());
                }
                _ => {
                    if in_clauses {
                        return Err(syntax("try body must precede catch/finally clauses"));
                    }
                    body.push(*form);
                }
            }
        }
        let has_finally = finally.is_some();
        let finally_forms = finally.unwrap_or_default();

        let mark = self.func().next_register;
        let result_reg = self.reserve()?;
        let pending_reg = self.reserve()?;
        let payload_reg = self.reserve()?;

        let scope_index = self.func().finallys.len();
        let outer = self.func().active_finallys.last().copied();
        self.func_mut().finallys.push(FinallyScope {
            pending_reg,
            entry_jumps: Vec::new(),
            return_jumps: Vec::new(),
            handler_indices: Vec::new(),
            end_jumps: Vec::new(),
        });
        if has_finally {
            self.func_mut().active_finallys.push(scope_index);
        }

        // --- body ---
        let body_mark = self.func().next_register;
        let body_start = self.func().code.len();
        if body.is_empty() {
            self.emit(OpCode::LoadNil, result_reg as u8, 0, 0);
        }
        for form in &body {
            self.free_to(body_mark);
            self.compile_expr_into(*form, result_reg)?;
        }
        let body_end = self.func().code.len();
        // Normal completion skips the catch dispatch.
        let normal_jump = self.emit_jump(OpCode::Jmp, 0);

        // --- catch dispatch ---
        let catch_start = self.func().code.len();
        if !catches.is_empty() {
            self.push_handler(
                body_start as u32,
                body_end as u32,
                catch_start as u32,
                payload_reg as u8,
            );
        } else if has_finally {
            let index = self.push_handler(body_start as u32, body_end as u32, 0, payload_reg as u8);
            self.func_mut().finallys[scope_index]
                .handler_indices
                .push(index);
        }

        for (pattern, handlers) in &catches {
            let mut failures = Vec::new();
            self.bind_pattern(*pattern, payload_reg, &mut failures, None)?;
            let handler_mark = self.func().next_register;
            let handler_start = self.func().code.len();
            for form in handlers {
                self.free_to(handler_mark);
                // Never a tail call: the finally epilogue must still run.
                self.compile_expr_into(*form, result_reg)?;
            }
            if handlers.is_empty() {
                self.emit(OpCode::LoadNil, result_reg as u8, 0, 0);
            }
            let handler_end = self.func().code.len();
            if has_finally {
                let index = self.push_handler(
                    handler_start as u32,
                    handler_end as u32,
                    0,
                    payload_reg as u8,
                );
                self.func_mut().finallys[scope_index]
                    .handler_indices
                    .push(index);
                self.emit(OpCode::LoadI, pending_reg as u8, 0, 0);
                let jump = self.emit_jump(OpCode::Jmp, 0);
                self.func_mut().finallys[scope_index].entry_jumps.push(jump);
            } else {
                self.emit(OpCode::Move, dst as u8, result_reg as u8, 0);
                let jump = self.emit_jump(OpCode::Jmp, 0);
                self.func_mut().finallys[scope_index].end_jumps.push(jump);
            }
            let next = self.func().code.len();
            for failure in failures {
                self.patch_jump_to(failure, next);
            }
        }

        // No-match path: run the finally (throw) or rethrow.
        if has_finally {
            self.emit(OpCode::LoadI, pending_reg as u8, 2, 0);
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[scope_index].entry_jumps.push(jump);
        } else {
            let tmp = self.reserve()?;
            self.emit_native_call(tmp, "throw", &[payload_reg])?;
        }

        // Rethrow site (used by the finally epilogue's throw case).
        let rethrow_site = self.func().code.len();
        if has_finally {
            let tmp = self.reserve()?;
            self.emit_native_call(tmp, "throw", &[payload_reg])?;
        }

        // Throw stub: handlers for the catch bodies jump here.
        if has_finally {
            let stub = self.func().code.len();
            let indices = self.func().finallys[scope_index].handler_indices.clone();
            for index in indices {
                self.patch_handler_target(index, stub as u32);
            }
            self.emit(OpCode::LoadI, pending_reg as u8, 2, 0);
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[scope_index].entry_jumps.push(jump);
        }

        // Normal completion of the body.
        let normal_label = self.func().code.len();
        self.patch_jump_to(normal_jump, normal_label);
        if has_finally {
            self.emit(OpCode::LoadI, pending_reg as u8, 0, 0);
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[scope_index].entry_jumps.push(jump);
        } else {
            self.emit(OpCode::Move, dst as u8, result_reg as u8, 0);
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[scope_index].end_jumps.push(jump);
        }

        // --- finally block and epilogue ---
        if has_finally {
            let finally_start = self.func().code.len();
            let entry_jumps =
                std::mem::take(&mut self.func_mut().finallys[scope_index].entry_jumps);
            for jump in entry_jumps {
                self.patch_jump_to(jump, finally_start);
            }
            let return_jumps =
                std::mem::take(&mut self.func_mut().finallys[scope_index].return_jumps);
            for jump in return_jumps {
                self.patch_jump_to(jump, finally_start);
            }

            // Compile the finally body (its own scope is no longer active).
            self.func_mut().active_finallys.pop();
            let fmark = self.func().next_register;
            let fresult = self.reserve()?;
            for form in &finally_forms {
                self.free_to(fmark);
                // Never a tail call: the pending-action epilogue must run.
                self.compile_expr_into(*form, fresult)?;
            }
            if finally_forms.is_empty() {
                self.emit(OpCode::LoadNil, fresult as u8, 0, 0);
            }
            self.free_to(fmark);

            // Epilogue: dispatch on the pending action.
            let tmp = self.reserve()?;
            self.emit(OpCode::LoadI, tmp as u8, 1, 0);
            self.emit(OpCode::Eq, tmp as u8, pending_reg as u8, tmp as u8);
            let return_jump = self.emit_jump(OpCode::JmpIf, tmp as u8);
            self.emit(OpCode::LoadI, tmp as u8, 2, 0);
            self.emit(OpCode::Eq, tmp as u8, pending_reg as u8, tmp as u8);
            let throw_jump = self.emit_jump(OpCode::JmpIf, tmp as u8);
            self.emit(OpCode::Move, dst as u8, result_reg as u8, 0);
            let end_jump = self.emit_jump(OpCode::Jmp, 0);
            self.func_mut().finallys[scope_index]
                .end_jumps
                .push(end_jump);

            let return_case = self.func().code.len();
            self.patch_jump_to(return_jump, return_case);
            if let Some(outer) = outer {
                let jump = self.emit_jump(OpCode::Jmp, 0);
                self.func_mut().finallys[outer].return_jumps.push(jump);
            } else {
                let slot = self.func().return_slot;
                self.emit(OpCode::Return, slot as u8, 1, 0);
            }

            let throw_case = self.func().code.len();
            self.patch_jump_to(throw_jump, throw_case);
            let jump = self.emit_jump(OpCode::Jmp, 0);
            self.patch_jump_to(jump, rethrow_site);
        }

        // Patch every `end` jump.
        let end = self.func().code.len();
        let end_jumps = std::mem::take(&mut self.func_mut().finallys[scope_index].end_jumps);
        for jump in end_jumps {
            self.patch_jump_to(jump, end);
        }
        self.free_to(mark);
        Ok(())
    }

    /// If `form` is a `(catch ...)` or `(finally ...)` clause, its keyword.
    fn try_clause_kind(&self, form: Value) -> Option<&'static str> {
        let items = self.vm.list_to_vec(form)?;
        let head = *items.first()?;
        match self.vm.unqualified_symbol_name(head)? {
            "catch" => Some("catch"),
            "finally" => Some("finally"),
            _ => None,
        }
    }

    fn push_handler(&mut self, start: u32, end: u32, target: u32, register: u8) -> usize {
        let func = self.func_mut();
        func.handlers.push(crate::bytecode::Handler {
            start,
            end,
            target,
            register,
        });
        func.handlers.len() - 1
    }

    fn patch_handler_target(&mut self, index: usize, target: u32) {
        self.func_mut().handlers[index].target = target;
    }

    fn build_list_form(&mut self, items: &[Value]) -> Value {
        let mut result = Value::NIL;
        for item in items.iter().rev() {
            result = self.vm.alloc_cons(*item, result);
        }
        result
    }

    fn build_call_with_head(&mut self, head: Value, args: &[Value]) -> Value {
        let mut items = Vec::with_capacity(args.len() + 1);
        items.push(head);
        items.extend_from_slice(args);
        self.build_list_form(&items)
    }

    fn build_call_form(&mut self, name: &str, args: &[Value]) -> Value {
        let head = self.vm.alloc_symbol(name);
        self.build_call_with_head(head, args)
    }

    // ------------------------------------------------------------------
    // Macros (P7)
    // ------------------------------------------------------------------

    /// Expand a macro call at compile time and compile the result.
    fn expand_macro(
        &mut self,
        dst: u16,
        var: ObjId,
        name: &str,
        args: &[Value],
        tail: bool,
    ) -> Result<()> {
        if self.macro_depth >= MAX_MACRO_DEPTH {
            return Err(syntax(format!(
                "macro expansion of `{name}` exceeded {MAX_MACRO_DEPTH} levels (possible infinite recursion)"
            )));
        }
        let function = self.vm.var_value(var);
        let expansion = self.vm.call_value(function, args)?;
        self.macro_depth += 1;
        let result = self.compile_expr_inner(expansion, dst, tail);
        self.macro_depth -= 1;
        result
    }

    fn compile_defmacro(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() < 2 {
            return Err(syntax(
                "defmacro expects a name, a parameter vector, and a body",
            ));
        }
        let name = self.definition_name(args[0])?;
        let mut rest = &args[1..];
        let mut doc: Option<Box<str>> = None;
        if let Some(Value::Ref(id)) = rest.first() {
            if let Object::String(text) = self.vm.obj(*id) {
                doc = Some(text.clone());
                rest = &rest[1..];
            }
        }
        if rest.is_empty() {
            return Err(syntax("defmacro requires a parameter vector"));
        }
        let proto = self.build_function(rest)?;
        if !proto.upvalue_specs.is_empty() {
            return Err(syntax("macros cannot capture local bindings"));
        }
        let function = self.vm.alloc_closure(proto);
        self.vm.push_root(function);
        let var = self.vm.ensure_var(self.current_ns, &name);
        self.vm.set_var_value(var, function);
        self.vm.set_var_metadata(var, doc, false);
        self.vm.mark_var_macro(var);
        self.vm.pop_root();
        self.emit(OpCode::LoadNil, dst as u8, 0, 0);
        Ok(())
    }

    // ------------------------------------------------------------------
    // Quasiquote (P7)
    // ------------------------------------------------------------------

    fn compile_quasiquote_form(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        if args.len() != 1 {
            return Err(syntax("quasiquote expects exactly one argument"));
        }
        self.compile_quasiquote(dst, args[0], 1)
    }

    fn compile_quasiquote(&mut self, dst: u16, template: Value, depth: usize) -> Result<()> {
        if let Some((tag, inner)) = self.quasiquote_special(template) {
            match tag {
                "unquote" => {
                    if depth == 1 {
                        return self.compile_expr_into(inner, dst);
                    }
                    return self.build_qq_tagged(dst, "unquote", inner, depth - 1);
                }
                "unquote-splicing" => {
                    if depth == 1 {
                        return Err(syntax("unquote-splicing is only valid inside a sequence"));
                    }
                    return self.build_qq_tagged(dst, "unquote-splicing", inner, depth - 1);
                }
                "quasiquote" => {
                    return self.build_qq_tagged(dst, "quasiquote", inner, depth + 1);
                }
                _ => {}
            }
        }
        match template {
            Value::Ref(id) => {
                match self.vm.obj(id) {
                    Object::Tuple(_) => return self.compile_qq_tuple(dst, id, depth),
                    Object::Struct(_) => return self.compile_qq_struct(dst, id, depth),
                    _ => {}
                }
                if self.vm.vector_items(id).is_some() {
                    return self.compile_qq_vector(dst, id, depth);
                }
                if self.vm.map_entries(id).is_some() {
                    return self.compile_qq_map(dst, id, depth);
                }
                if matches!(self.vm.obj(id), Object::Cons { .. }) {
                    return self.compile_qq_list(dst, template, depth);
                }
                self.load_constant(dst, template);
                Ok(())
            }
            _ => {
                self.load_constant(dst, template);
                Ok(())
            }
        }
    }

    fn quasiquote_special(&self, template: Value) -> Option<(&'static str, Value)> {
        let items = self.vm.list_to_vec(template)?;
        if items.len() != 2 {
            return None;
        }
        let name = self.vm.unqualified_symbol_name(items[0])?;
        match name {
            "unquote" => Some(("unquote", items[1])),
            "unquote-splicing" => Some(("unquote-splicing", items[1])),
            "quasiquote" => Some(("quasiquote", items[1])),
            _ => None,
        }
    }

    fn build_qq_tagged(&mut self, dst: u16, tag: &str, inner: Value, depth: usize) -> Result<()> {
        let symbol = self.vm.alloc_symbol(tag);
        self.load_constant(dst, symbol);
        let mark = self.func().next_register;
        let inner_register = self.compile_qq_expr(inner, depth)?;
        let tail_register = self.reserve()?;
        self.load_constant(tail_register, Value::NIL);
        self.emit(
            OpCode::Cons,
            tail_register as u8,
            inner_register as u8,
            tail_register as u8,
        );
        self.emit(OpCode::Cons, dst as u8, dst as u8, tail_register as u8);
        self.free_to(mark);
        Ok(())
    }

    fn compile_qq_expr(&mut self, template: Value, depth: usize) -> Result<u16> {
        let dst = self.reserve()?;
        self.compile_quasiquote(dst, template, depth)?;
        Ok(dst)
    }

    fn compile_qq_list(&mut self, dst: u16, template: Value, depth: usize) -> Result<()> {
        let (elements, tail) = self.cons_chain(template);
        self.build_qq_sequence(dst, &elements, tail, depth)
    }

    fn compile_qq_vector(&mut self, dst: u16, id: ObjId, depth: usize) -> Result<()> {
        let items = self.vm.vector_items(id).expect("vector item");
        let mark = self.func().next_register;
        let list = self.reserve()?;
        self.build_qq_sequence(list, &items, Value::NIL, depth)?;
        self.emit(OpCode::ToVector, dst as u8, list as u8, 0);
        self.free_to(mark);
        Ok(())
    }

    fn compile_qq_tuple(&mut self, dst: u16, id: ObjId, depth: usize) -> Result<()> {
        let items = self.vm.vector_items(id).expect("tuple item");
        let mark = self.func().next_register;
        let list = self.reserve()?;
        self.build_qq_sequence(list, &items, Value::NIL, depth)?;
        self.emit(OpCode::ToTuple, dst as u8, list as u8, 0);
        self.free_to(mark);
        Ok(())
    }

    fn compile_qq_map(&mut self, dst: u16, id: ObjId, depth: usize) -> Result<()> {
        let entries = self.vm.map_entries(id).expect("map entries");
        if entries.len() > u8::MAX as usize {
            return Err(syntax("map literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for (key, value) in &entries {
            self.compile_qq_expr(*key, depth)?;
            self.compile_qq_expr(*value, depth)?;
        }
        self.emit(OpCode::NewMap, base as u8, entries.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn compile_qq_struct(&mut self, dst: u16, id: ObjId, depth: usize) -> Result<()> {
        let entries = self.vm.map_entries(id).expect("struct entries");
        if entries.len() > u8::MAX as usize {
            return Err(syntax("struct literal too large"));
        }
        let mark = self.func().next_register;
        let base = self.region_base(dst)?;
        for (key, value) in &entries {
            self.compile_qq_expr(*key, depth)?;
            self.compile_qq_expr(*value, depth)?;
        }
        self.emit(OpCode::NewStruct, base as u8, entries.len() as u8, 0);
        if base != dst {
            self.emit(OpCode::Move, dst as u8, base as u8, 0);
        }
        self.free_to(mark);
        Ok(())
    }

    fn build_qq_sequence(
        &mut self,
        dst: u16,
        elements: &[Value],
        tail: Value,
        depth: usize,
    ) -> Result<()> {
        self.compile_quasiquote(dst, tail, depth)?;
        for element in elements.iter().rev() {
            let mark = self.func().next_register;
            if depth == 1 {
                if let Some(inner) = self.unquote_splicing(*element) {
                    let segment = self.compile_expr(inner)?;
                    self.emit(OpCode::Append, dst as u8, segment as u8, dst as u8);
                    self.free_to(mark);
                    continue;
                }
            }
            let item = self.compile_qq_expr(*element, depth)?;
            self.emit(OpCode::Cons, dst as u8, item as u8, dst as u8);
            self.free_to(mark);
        }
        Ok(())
    }

    fn unquote_splicing(&self, element: Value) -> Option<Value> {
        let items = self.vm.list_to_vec(element)?;
        if items.len() != 2 {
            return None;
        }
        if self.vm.unqualified_symbol_name(items[0]) == Some("unquote-splicing") {
            Some(items[1])
        } else {
            None
        }
    }

    fn cons_chain(&self, value: Value) -> (Vec<Value>, Value) {
        let mut elements = Vec::new();
        let mut current = value;
        while let Value::Ref(id) = current {
            if let Object::Cons { car, cdr } = self.vm.obj(id) {
                elements.push(*car);
                current = *cdr;
            } else {
                break;
            }
        }
        (elements, current)
    }

    fn compile_ns(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        let Some(name_value) = args.first() else {
            return Err(syntax("ns requires a namespace name"));
        };
        let name = self
            .vm
            .unqualified_symbol_name(*name_value)
            .map(str::to_string)
            .ok_or_else(|| syntax("ns name must be an unqualified symbol"))?;
        let namespace = self.vm.ensure_namespace(&name);
        self.vm.set_current_namespace(namespace);
        self.current_ns = namespace;
        for clause in &args[1..] {
            self.compile_ns_clause(namespace, *clause)?;
        }
        self.emit(OpCode::LoadNil, dst as u8, 0, 0);
        Ok(())
    }

    fn compile_ns_clause(&mut self, namespace: ObjId, clause: Value) -> Result<()> {
        let items = self
            .vm
            .list_to_vec(clause)
            .ok_or_else(|| syntax("ns clauses must be lists"))?;
        let Some(head) = items.first().copied() else {
            return Err(syntax("empty ns clause"));
        };
        match self.vm.unqualified_keyword_name(head) {
            Some("require") => {
                for spec in &items[1..] {
                    self.require_spec(namespace, *spec)?;
                }
                Ok(())
            }
            Some(other) => Err(syntax(format!("unsupported ns clause: :{other}"))),
            None => Err(syntax("ns clause head must be a keyword")),
        }
    }

    /// One `:require` spec: a bare module symbol or `[module option...]`.
    fn require_spec(&mut self, namespace: ObjId, spec: Value) -> Result<()> {
        if let Some(items) = self.vector_of(spec) {
            let Some(module_value) = items.first().copied() else {
                return Err(syntax("empty :require spec"));
            };
            let module = self
                .vm
                .unqualified_symbol_name(module_value)
                .map(str::to_string)
                .ok_or_else(|| syntax(":require module must be an unqualified symbol"))?;
            let target = self.vm.require(&module)?;
            crate::vm::apply_require_options(self.vm, namespace, target, &items[1..])?;
            return Ok(());
        }
        if let Some(module) = self.vm.unqualified_symbol_name(spec).map(str::to_string) {
            self.vm.require(&module)?;
            return Ok(());
        }
        Err(syntax(":require spec must be a symbol or a vector"))
    }

    fn vector_of(&self, value: Value) -> Option<Vec<Value>> {
        match value {
            Value::Ref(id) => self.vm.vector_items(id),
            _ => None,
        }
    }

    fn definition_name(&self, value: Value) -> Result<Box<str>> {
        self.vm
            .unqualified_symbol_name(value)
            .map(Box::<str>::from)
            .ok_or_else(|| syntax("definitions must use an unqualified name"))
    }

    // ------------------------------------------------------------------
    // Functions and names
    // ------------------------------------------------------------------

    fn compile_fn(&mut self, dst: u16, args: &[Value]) -> Result<()> {
        let proto = self.build_function(args)?;
        let index = self.func_mut().protos.len();
        self.func_mut().protos.push(proto);
        self.emit(OpCode::Closure, dst as u8, index as u8, 0);
        Ok(())
    }

    /// Compile `(fn params body...)` into a prototype without emitting a
    /// `CLOSURE`. Shared by `fn` and `defmacro`.
    fn build_function(&mut self, args: &[Value]) -> Result<Rc<FunctionProto>> {
        if args.is_empty() {
            return Err(syntax("fn requires a parameter vector"));
        }
        let params_value = args[0];
        let body = &args[1..];
        let param_items = match params_value {
            Value::Nil => Vec::new(),
            Value::Ref(id) => self
                .vm
                .vector_items(id)
                .ok_or_else(|| syntax("fn parameter list must be a vector"))?,
            _ => return Err(syntax("fn parameter list must be a vector")),
        };
        let (required, optionals, rest) = self.parse_sequence_pattern(&param_items)?;
        let arity = required.len();
        let max_arity = arity + optionals.len();
        let variadic = rest.is_some();
        let pack_args = variadic || !optionals.is_empty();
        if max_arity > u8::MAX as usize {
            return Err(syntax("too many parameters"));
        }
        let first_register = if pack_args { 1 } else { arity as u16 };
        self.funcs.push(FuncState {
            name: None,
            arity: arity as u8,
            max_arity: max_arity as u8,
            variadic,
            code: Vec::new(),
            constants: Vec::new(),
            protos: Vec::new(),
            locals: Vec::new(),
            upvalues: Vec::new(),
            next_register: first_register,
            max_register: first_register,
            base_register: first_register,
            return_slot: 0,
            handlers: Vec::new(),
            finallys: Vec::new(),
            active_finallys: Vec::new(),
        });

        let mut failures = Vec::new();
        if pack_args {
            // The VM packs the arguments into a list at R[0]; bind the
            // parameter vector as a pattern against it.
            self.bind_pattern(params_value, 0, &mut failures, None)?;
        } else {
            for (index, pattern) in required.iter().enumerate() {
                self.bind_pattern(*pattern, index as u16, &mut failures, None)?;
            }
        }
        self.emit_failure_abort(failures);

        // Reserve a slot for pending `return` values and set the temporary
        // floor above the parameters (P12).
        let return_slot = self.reserve()?;
        let base_register = self.func().next_register;
        self.func_mut().return_slot = return_slot;
        self.func_mut().base_register = base_register;

        let result_register = self.reserve()?;
        if let Some((last, init)) = body.split_last() {
            for form in init {
                self.compile_expr_into(*form, result_register)?;
            }
            self.compile_tail_into(*last, result_register)?;
        } else {
            self.emit(OpCode::LoadNil, result_register as u8, 0, 0);
        }
        self.emit(OpCode::Return, result_register as u8, 1, 0);

        let state = self.funcs.pop().expect("compiler has a function state");
        Ok(Rc::new(FunctionProto {
            name: state.name,
            arity: state.arity,
            max_arity: state.max_arity,
            variadic: state.variadic,
            max_registers: state.max_register,
            constants: state.constants,
            code: state.code,
            upvalue_specs: state.upvalues,
            protos: state.protos,
            handlers: state.handlers,
        }))
    }

    /// Split a parameter vector into required patterns and an optional `&`
    /// rest pattern.
    fn resolve_name(&mut self, namespace: Option<&str>, name: &str) -> Result<NameRef> {
        // Locals and upvalues are always unqualified names.
        if namespace.is_none() {
            let func = self.funcs.len() - 1;
            if let Some(register) = self.find_local(func, name) {
                return Ok(NameRef::Local(register));
            }
            if let Some(index) = self.resolve_upvalue(func, name) {
                return Ok(NameRef::Upvalue(index));
            }
        }
        if let Some(var) = self.vm.resolve_parts(self.current_ns, namespace, name) {
            return Ok(NameRef::Var(var));
        }
        let qualified = match namespace {
            Some(namespace) => format!("{namespace}/{name}"),
            None => name.to_string(),
        };
        Err(Error::exception(
            "syntax",
            format!("unbound symbol: {qualified}"),
        ))
    }

    fn find_local(&self, func: usize, name: &str) -> Option<u16> {
        self.funcs[func]
            .locals
            .iter()
            .rev()
            .find(|local| &*local.name == name)
            .map(|local| local.register)
    }

    fn resolve_upvalue(&mut self, func: usize, name: &str) -> Option<u16> {
        if func == 0 {
            return None;
        }
        let parent = func - 1;
        if let Some(register) = self.find_local(parent, name) {
            return Some(self.add_upvalue(func, UpvalueSpec::ParentLocal(register)));
        }
        if let Some(index) = self.resolve_upvalue(parent, name) {
            return Some(self.add_upvalue(func, UpvalueSpec::ParentUpvalue(index)));
        }
        None
    }

    fn add_upvalue(&mut self, func: usize, spec: UpvalueSpec) -> u16 {
        if let Some(index) = self.funcs[func]
            .upvalues
            .iter()
            .position(|existing| *existing == spec)
        {
            return index as u16;
        }
        self.funcs[func].upvalues.push(spec);
        (self.funcs[func].upvalues.len() - 1) as u16
    }
}

fn syntax(message: impl Into<String>) -> Error {
    Error::exception("syntax", message)
}
