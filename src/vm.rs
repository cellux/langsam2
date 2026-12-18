//! The Langsam virtual machine.
//!
//! P2 gave the VM its heap, explicit root stack, and collector. P3 added the
//! reader. P4 adds the register-machine execution engine: a contiguous value
//! stack, call frames with frame reuse for tail calls, closures, and the
//! bytecode interpreter (D1).

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use crate::bytecode::{self, FunctionProto, OpCode, UpvalueSpec};
use crate::error::{Error, Result};
use crate::gc::{self, GcStats};
use crate::heap::{Heap, NativeFn, Object, Upvalue, UpvalueState};
use crate::map::{Map, PromotedMap, INLINE_LIMIT};
use crate::namespace::{Namespace, Var};
use crate::reader::{ReadContext, Reader};
use crate::value::{ObjId, Value};

/// A shared upvalue cell.
type UpvalueRef = Rc<RefCell<Upvalue>>;

/// Method implementations stored for one `(protocol, type)` pair.
pub(crate) type ExtensionMethods = Vec<(Box<str>, Value)>;

/// Configuration for a [`Vm`].
#[derive(Debug, Clone)]
pub struct Config {
    /// Print the result of each top-level REPL form.
    pub print_results: bool,
    /// Enable expensive internal consistency checks.
    pub debug_checks: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            print_results: true,
            debug_checks: cfg!(debug_assertions),
        }
    }
}

/// One activation record.
struct Frame {
    proto: Rc<FunctionProto>,
    base: usize,
    upvalues: Vec<UpvalueRef>,
    caller_pc: usize,
    caller_base: usize,
    ret_reg: u8,
    top: bool,
    /// The instruction currently executing (for exception dispatch, P12).
    pc: usize,
}

/// What happens after a `RETURN` (or a native call in tail position).
enum ReturnOutcome {
    /// The entry frame returned; evaluation is complete.
    Done(Value),
    /// Control returns to the caller frame; the interpreter state is restored.
    Caller {
        proto: Rc<FunctionProto>,
        base: usize,
        pc: usize,
        upvalues: Vec<UpvalueRef>,
    },
}

/// The Langsam virtual machine.
///
/// Owns the object heap, the native root stack, and the value stack. All heap
/// access goes through the VM (D2); objects are not handed out as long-lived
/// `&mut` references.
pub struct Vm {
    config: Config,
    pub(crate) heap: Heap,
    roots: Vec<Value>,
    stack: Vec<Value>,
    frames: Vec<Frame>,
    peak_frames: usize,
    namespaces: HashMap<Box<str>, ObjId>,
    pub(crate) current_namespace: ObjId,
    pub(crate) core_namespace: ObjId,
    open_upvalues: Vec<UpvalueRef>,
    gensym_counter: u64,
    pub(crate) types: HashMap<Box<str>, ObjId>,
    /// Next id handed to a user-defined type descriptor (P10).
    pub(crate) next_type_id: u32,
    pub(crate) builtin_protocols: HashMap<Box<str>, ObjId>,
    /// `(protocol, method-symbol) -> default implementation`.
    pub(crate) defaults: HashMap<(ObjId, ObjId), Value>,
    /// `(protocol, type) -> [(method-name, implementation)]`.
    pub(crate) extensions: HashMap<(ObjId, ObjId), ExtensionMethods>,
    /// Bumped whenever an implementation changes; invalidates `method_cache`.
    pub(crate) generation: u64,
    /// `(protocol, type, method-symbol) -> resolved implementation`.
    pub(crate) method_cache: HashMap<(ObjId, ObjId, ObjId), Value>,
    /// Embedded module sources: name -> source (D10).
    embedded: HashMap<Box<str>, &'static str>,
    /// Loaded modules: name -> namespace (D10).
    module_cache: HashMap<Box<str>, ObjId>,
    /// The in-progress `require` stack, for cycle detection (D10).
    loading: Vec<Box<str>>,
    /// Identities currently being hashed, for cycle detection (P18).
    hash_seen: Vec<ObjId>,
    /// Nesting depth of the active hash operation (P18).
    hash_depth: usize,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    /// Create a VM with the default configuration.
    pub fn new() -> Self {
        Self::with_config(Config::default())
    }

    /// Create a VM with an explicit configuration.
    pub fn with_config(config: Config) -> Self {
        let mut vm = Vm {
            config,
            heap: Heap::new(),
            roots: Vec::new(),
            stack: Vec::new(),
            frames: Vec::new(),
            peak_frames: 0,
            namespaces: HashMap::new(),
            current_namespace: ObjId::from_parts(0, 0),
            core_namespace: ObjId::from_parts(0, 0),
            open_upvalues: Vec::new(),
            gensym_counter: 0,
            types: HashMap::new(),
            next_type_id: 1000,
            builtin_protocols: HashMap::new(),
            defaults: HashMap::new(),
            extensions: HashMap::new(),
            generation: 0,
            method_cache: HashMap::new(),
            embedded: HashMap::new(),
            module_cache: HashMap::new(),
            loading: Vec::new(),
            hash_seen: Vec::new(),
            hash_depth: 0,
        };
        vm.core_namespace = vm.ensure_namespace("langsam.core");
        vm.current_namespace = vm.ensure_namespace("user");
        vm.install_builtin_types();
        vm.install_builtin_protocols();
        vm.install_natives();
        vm.register_embedded_modules();
        vm.load_core()
            .unwrap_or_else(|err| panic!("embedded core library failed to load: {err}"));
        vm
    }

    /// The active configuration.
    pub fn config(&self) -> &Config {
        &self.config
    }

    // ------------------------------------------------------------------
    // Allocation
    // ------------------------------------------------------------------

    /// Allocate an arbitrary object. Internal; typed allocators below are the
    /// supported surface.
    pub(crate) fn alloc_object(&mut self, object: Object) -> ObjId {
        self.heap.alloc(object)
    }

    pub fn alloc_string(&mut self, value: impl Into<String>) -> Value {
        let id = self.alloc_object(Object::String(value.into().into_boxed_str()));
        Value::object(id)
    }

    pub fn alloc_buffer(&mut self, bytes: Vec<u8>) -> Value {
        let id = self.alloc_object(Object::Buffer(bytes));
        Value::object(id)
    }

    /// Intern and return an unqualified symbol value.
    pub fn alloc_symbol(&mut self, name: &str) -> Value {
        Value::object(self.heap.intern_symbol(None, name))
    }

    /// Intern and return a symbol value from its namespace/name components.
    pub fn alloc_symbol_parts(&mut self, namespace: Option<&str>, name: &str) -> Value {
        Value::object(self.heap.intern_symbol(namespace, name))
    }

    /// Intern and return an unqualified keyword value.
    pub fn alloc_keyword(&mut self, name: &str) -> Value {
        Value::object(self.heap.intern_keyword(None, name))
    }

    /// Intern and return a keyword value from its namespace/name components.
    pub fn alloc_keyword_parts(&mut self, namespace: Option<&str>, name: &str) -> Value {
        Value::object(self.heap.intern_keyword(namespace, name))
    }

    pub fn alloc_cons(&mut self, car: Value, cdr: Value) -> Value {
        let id = self.alloc_object(Object::Cons { car, cdr });
        Value::object(id)
    }

    pub fn alloc_vector(&mut self, items: Vec<Value>) -> Value {
        let id = self.alloc_object(Object::Vector(items));
        Value::object(id)
    }

    /// Allocate an immutable tuple from `items`.
    pub fn alloc_tuple(&mut self, items: Vec<Value>) -> Value {
        let id = self.alloc_object(Object::Tuple(items));
        Value::object(id)
    }

    /// Allocate an immutable struct from already-validated entries.
    pub fn alloc_struct(&mut self, entries: Vec<(Value, Value)>) -> Value {
        let map = self.map_from_raw(entries);
        let id = self.alloc_object(Object::Struct(map));
        Value::object(id)
    }

    /// Build a mutable map through validating insertion.
    pub(crate) fn build_map(&mut self, entries: Vec<(Value, Value)>) -> Result<Value> {
        let mut map = Map::empty();
        for (key, value) in entries {
            self.map_insert(&mut map, key, value)?;
        }
        let id = self.alloc_object(Object::Map(map));
        Ok(Value::object(id))
    }

    /// Build an immutable struct through validating insertion.
    pub(crate) fn build_struct(&mut self, entries: Vec<(Value, Value)>) -> Result<Value> {
        let mut map = Map::empty();
        for (key, value) in entries {
            self.map_insert(&mut map, key, value)?;
        }
        let id = self.alloc_object(Object::Struct(map));
        Ok(Value::object(id))
    }

    /// Allocate a map from raw entries.
    ///
    /// This is the low-level constructor used by the reader and by copying. It
    /// preserves entry order, does not deduplicate, and does not validate keys;
    /// compiled literals and `put!` go through the validating insertion path
    /// instead. Large raw maps are promoted so lookups stay hash-backed.
    pub fn alloc_map(&mut self, entries: Vec<(Value, Value)>) -> Value {
        let map = self.map_from_raw(entries);
        let id = self.alloc_object(Object::Map(map));
        Value::object(id)
    }

    pub fn alloc_exception(&mut self, payload: Value) -> Value {
        let id = self.alloc_object(Object::Exception { payload });
        Value::object(id)
    }

    pub(crate) fn alloc_function(
        &mut self,
        proto: Rc<FunctionProto>,
        upvalues: Vec<UpvalueRef>,
    ) -> Value {
        let id = self.alloc_object(Object::Function { proto, upvalues });
        Value::object(id)
    }

    /// Allocate a closure with no captured upvalues.
    pub(crate) fn alloc_closure(&mut self, proto: Rc<FunctionProto>) -> Value {
        self.alloc_function(proto, Vec::new())
    }

    // ------------------------------------------------------------------
    // Namespaces and Vars
    // ------------------------------------------------------------------

    /// The id of the `langsam.core` namespace.
    pub fn core_namespace(&self) -> ObjId {
        self.core_namespace
    }

    /// The current namespace.
    pub fn current_namespace(&self) -> ObjId {
        self.current_namespace
    }

    /// Switch the current namespace.
    pub fn set_current_namespace(&mut self, namespace: ObjId) {
        self.current_namespace = namespace;
    }

    /// Allocate (or return) a namespace by name.
    pub fn ensure_namespace(&mut self, name: &str) -> ObjId {
        if let Some(&id) = self.namespaces.get(name) {
            return id;
        }
        let id = self.alloc_object(Object::Namespace(Namespace::new(name)));
        self.namespaces.insert(Box::from(name), id);
        id
    }

    /// Look up a namespace by name.
    pub fn find_namespace(&self, name: &str) -> Option<ObjId> {
        self.namespaces.get(name).copied()
    }

    // ------------------------------------------------------------------
    // Modules (D10)
    // ------------------------------------------------------------------

    /// Register the modules embedded in the binary.
    fn register_embedded_modules(&mut self) {
        self.register_module("langsam.core", crate::embedded::CORE);
        for &(name, source) in crate::embedded::MODULES {
            self.register_module(name, source);
        }
    }

    /// Register an embedded module by name (D10).
    pub fn register_module(&mut self, name: &str, source: &'static str) {
        self.embedded.insert(Box::from(name), source);
    }

    /// Load the embedded core library into `langsam.core` (idempotent, D10).
    pub fn load_core(&mut self) -> Result<()> {
        self.require("langsam.core")?;
        Ok(())
    }

    /// Resolve and load an embedded module once, returning its namespace
    /// (D10): cache hit, or compile and execute the source; cyclic chains are
    /// an error.
    pub fn require(&mut self, name: &str) -> Result<ObjId> {
        if let Some(&namespace) = self.module_cache.get(name) {
            return Ok(namespace);
        }
        if self.loading.iter().any(|entry| &**entry == name) {
            let chain = self
                .loading
                .iter()
                .map(|entry| &**entry)
                .collect::<Vec<_>>()
                .join(" -> ");
            return Err(Error::exception(
                "require",
                format!("cyclic require: {chain} -> {name}"),
            ));
        }
        let Some(&source) = self.embedded.get(name) else {
            return Err(Error::exception(
                "require",
                format!("module not found: {name}"),
            ));
        };
        let namespace = self.ensure_namespace(name);
        self.loading.push(Box::from(name));
        let saved = self.current_namespace;
        self.current_namespace = namespace;
        let result = match self.read_all(source) {
            Ok(forms) => self.eval_forms(&forms),
            Err(err) => Err(err),
        };
        self.current_namespace = saved;
        self.loading.pop();
        result?;
        self.module_cache.insert(Box::from(name), namespace);
        Ok(namespace)
    }

    /// The name of a namespace.
    pub fn namespace_name(&self, namespace: ObjId) -> &str {
        match self.heap.get(namespace) {
            Object::Namespace(ns) => &ns.name,
            _ => "<not-a-namespace>",
        }
    }

    /// Ensure a Var exists in `namespace` and return it.
    pub fn ensure_var(&mut self, namespace: ObjId, name: &str) -> ObjId {
        if let Some(id) = self.find_var(namespace, name) {
            return id;
        }
        let namespace_name = self.namespace_name(namespace).to_string();
        let id = self.alloc_object(Object::Var(Var::new(namespace_name.as_str(), name)));
        if let Object::Namespace(ns) = self.heap.get_mut(namespace) {
            ns.vars.insert(Box::from(name), id);
        }
        id
    }

    /// Look up a Var in a namespace.
    pub fn find_var(&self, namespace: ObjId, name: &str) -> Option<ObjId> {
        match self.heap.get(namespace) {
            Object::Namespace(ns) => ns.vars.get(name).copied(),
            _ => None,
        }
    }

    /// Look up a namespace alias in a namespace.
    pub fn find_alias(&self, namespace: ObjId, alias: &str) -> Option<ObjId> {
        match self.heap.get(namespace) {
            Object::Namespace(ns) => ns.aliases.get(alias).copied(),
            _ => None,
        }
    }

    /// Look up a referred Var in a namespace.
    pub fn find_refer(&self, namespace: ObjId, name: &str) -> Option<ObjId> {
        match self.heap.get(namespace) {
            Object::Namespace(ns) => ns.refers.get(name).copied(),
            _ => None,
        }
    }

    /// The value stored in a Var.
    pub fn var_value(&self, var: ObjId) -> Value {
        match self.heap.get(var) {
            Object::Var(var) => var.root,
            _ => Value::NIL,
        }
    }

    /// The namespace name a Var belongs to.
    pub fn var_namespace(&self, var: ObjId) -> &str {
        match self.heap.get(var) {
            Object::Var(var) => &var.namespace,
            _ => "",
        }
    }

    /// The name of a Var.
    pub fn var_name(&self, var: ObjId) -> &str {
        match self.heap.get(var) {
            Object::Var(var) => &var.name,
            _ => "",
        }
    }

    /// Set the value stored in a Var.
    pub fn set_var_value(&mut self, var: ObjId, value: Value) {
        if let Object::Var(var) = self.heap.get_mut(var) {
            var.root = value;
        }
    }

    /// Set a Var's documentation and privacy metadata.
    pub fn set_var_metadata(&mut self, var: ObjId, doc: Option<Box<str>>, private: bool) {
        if let Object::Var(var) = self.heap.get_mut(var) {
            if doc.is_some() {
                var.doc = doc;
            }
            if private {
                var.is_private = true;
            }
        }
    }

    /// Whether a Var is a macro.
    pub fn var_is_macro(&self, var: ObjId) -> bool {
        matches!(self.heap.get(var), Object::Var(v) if v.is_macro)
    }

    /// Bind `alias` to a namespace.
    pub fn alias_namespace(&mut self, namespace: ObjId, alias: &str, target: ObjId) {
        if let Object::Namespace(ns) = self.heap.get_mut(namespace) {
            ns.aliases.insert(Box::from(alias), target);
        }
    }

    /// Refer a Var into a namespace under `name`.
    pub fn refer_var(&mut self, namespace: ObjId, name: &str, var: ObjId) {
        if let Object::Namespace(ns) = self.heap.get_mut(namespace) {
            ns.refers.insert(Box::from(name), var);
        }
    }

    // ------------------------------------------------------------------
    // Natives and macro tooling (P7)
    // ------------------------------------------------------------------

    /// Allocate a native function object.
    pub(crate) fn alloc_native(&mut self, name: &str, function: NativeFn) -> Value {
        let id = self.alloc_object(Object::Native {
            name: name.into(),
            function,
        });
        Value::object(id)
    }

    /// Allocate a fresh, unique symbol (P7/P8).
    pub(crate) fn fresh_symbol(&mut self, prefix: &str) -> Value {
        self.gensym_counter += 1;
        let name = format!("{prefix}__{}", self.gensym_counter);
        self.alloc_symbol(&name)
    }

    fn string_value(&self, value: Value) -> Option<&str> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::String(text) => Some(text),
                _ => None,
            },
            _ => None,
        }
    }

    /// The string form of a value for `str`/`format`.
    pub(crate) fn string_form(&self, value: Value) -> String {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::String(text) => text.to_string(),
                Object::Symbol { .. } | Object::Keyword { .. } => self.repr(value),
                Object::StringSlice { base, start, end } => match self.heap.get(*base) {
                    Object::String(text) => text.chars().skip(*start).take(*end - *start).collect(),
                    _ => self.repr(value),
                },
                Object::Exception { payload } => self.string_form(*payload),
                _ => self.repr(value),
            },
            _ => self.repr(value),
        }
    }

    /// Whether a value can be invoked as a function (P8/P9/P10).
    fn is_invokable(&self, value: Value) -> bool {
        if let Value::Ref(id) = value {
            if matches!(
                self.heap.get(id),
                Object::Keyword { .. }
                    | Object::Map(_)
                    | Object::Struct(_)
                    | Object::Vector(_)
                    | Object::Tuple(_)
                    | Object::VectorSlice { .. }
                    | Object::Method { .. }
                    | Object::Type { .. }
            ) {
                return true;
            }
        }
        self.extension_for("Invokable", "invoke", value).is_some()
    }

    /// Mark a Var as a macro.
    pub fn mark_var_macro(&mut self, var: ObjId) {
        if let Object::Var(var) = self.heap.get_mut(var) {
            var.is_macro = true;
        }
    }

    fn define_native(&mut self, name: &str, function: NativeFn) {
        let value = self.alloc_native(name, function);
        self.push_root(value);
        let var = self.ensure_var(self.core_namespace, name);
        self.set_var_value(var, value);
        self.pop_root();
    }

    fn define_native_macro(&mut self, name: &str, function: NativeFn) {
        let value = self.alloc_native(name, function);
        self.push_root(value);
        let var = self.ensure_var(self.core_namespace, name);
        self.set_var_value(var, value);
        self.mark_var_macro(var);
        self.pop_root();
    }

    fn install_natives(&mut self) {
        self.define_native("gensym", native_gensym);
        self.define_native("macroexpand-1", native_macroexpand_1);
        self.define_native("macroexpand", native_macroexpand);
        self.define_native("qualify-symbol", native_qualify_symbol);
        self.define_native("resolve", native_resolve);
        self.define_native_macro("with-gensyms", native_with_gensyms);
        self.define_native_macro("defn", native_defn);
        self.define_native_macro("defn-", native_defn_private);
        self.define_native_macro("declare", native_declare);
        self.define_native_macro("def-", native_def_private);
        self.define_native_macro("when-let", native_when_let);
        self.define_native_macro("while-let", native_while_let);
        self.define_native_macro("when-match", native_when_match);
        self.define_native_macro("while-match", native_while_match);
        self.define_native_macro("cond-let", native_cond_let);
        self.define_native_macro("cond-match", native_cond_match);
        // P8 collections and mutation.
        self.define_native("get", native_get);
        self.define_native("contains?", native_contains);
        self.define_native("associative?", native_associative_p);
        self.define_native("key-present?", native_key_present);
        self.define_native("put!", native_put);
        self.define_native("del!", native_del);
        self.define_native("len", native_len);
        self.define_native("slice", native_slice);
        self.define_native("copy", native_copy);
        self.define_native("deepcopy", native_deepcopy);
        self.define_native("apply", native_apply);
        self.define_native("gep", native_gep);
        self.define_native("set-ref!", native_set_ref);
        self.define_native("deref", native_deref);
        self.define_native("iter", native_iter);
        self.define_native("next", native_next);
        self.define_native("repr", native_repr);
        self.define_native("str", native_str);
        self.define_native("symbol-name", native_symbol_name);
        self.define_native("symbol-namespace", native_symbol_namespace);
        self.define_native("symbol-parts", native_symbol_parts);
        self.define_native("keyword-name", native_keyword_name);
        self.define_native("keyword-namespace", native_keyword_namespace);
        self.define_native("keyword-parts", native_keyword_parts);
        self.define_native("hash", native_hash);
        self.define_native("format", native_format);
        self.define_native_macro("swap!", native_swap);
        self.define_native_macro("swap-ref!", native_swap_ref);
        self.define_native_macro("inc!", native_inc);
        self.define_native_macro("inc-ref!", native_inc_ref);
        self.define_native_macro("dec!", native_dec);
        self.define_native_macro("dec-ref!", native_dec_ref);
        // First-class arithmetic/comparison (D6); the compiler still emits
        // specialized opcodes for these in operator position.
        self.define_native("+", native_add);
        self.define_native("-", native_sub);
        self.define_native("*", native_mul);
        self.define_native("/", native_div);
        self.define_native("mod", native_mod);
        self.define_native("=", native_eq);
        self.define_native("not=", native_neq);
        self.define_native("<", native_lt);
        self.define_native("<=", native_le);
        self.define_native(">", native_gt);
        self.define_native(">=", native_ge);
        self.define_native("not", native_not);
        self.define_native("eq", native_identity_eq);
        self.define_native("cmp", native_cmp);
        // Constructors and cons accessors (D6).
        self.define_native("cons", native_cons);
        self.define_native("car", native_car);
        self.define_native("cdr", native_cdr);
        self.define_native("list", native_list);
        self.define_native("reverse", native_reverse);
        self.define_native("vector", native_vector);
        self.define_native("tuple", native_tuple);
        self.define_native("buffer", native_buffer);
        // P9 protocols and types.
        self.define_native_macro("defprotocol", crate::protocols::native_defprotocol);
        self.define_native_macro("extend-type", crate::protocols::native_extend_type);
        self.define_native("extend*", crate::protocols::native_extend_star);
        self.define_native(
            "register-default",
            crate::protocols::native_register_default,
        );
        self.define_native("protocol?", crate::protocols::native_protocol_p);
        self.define_native("type-isa?", crate::types::native_isa);
        self.define_native("type", crate::types::native_type);
        self.define_native("type?", crate::types::native_type_p);
        // P10 records and descriptors.
        self.define_native_macro("deftype", crate::types::native_deftype);
        self.define_native("record?", crate::types::native_record_p);
        self.define_native("type-name", crate::types::native_type_name);
        self.define_native("set-type-meta!", crate::types::native_set_type_meta);
        self.define_native("type-meta", crate::types::native_type_meta);
        // P12 exceptions, assertions, and eval.
        self.define_native("throw", native_throw);
        self.define_native("raise", native_raise);
        self.define_native("ex-kind", native_ex_kind);
        self.define_native("ex-message", native_ex_message);
        self.define_native_macro("assert", native_assert);
        self.define_native("eval", native_eval);
        self.define_native("gc", native_gc);
        // P13 namespaces and modules.
        self.define_native("require", native_require);
        self.define_native("in-ns", native_in_ns);
        self.define_native("alias", native_alias);
        self.define_native("refer", native_refer);
        self.define_native("read-string", native_read_string);
        self.define_native("symbol", native_symbol);
        self.define_native("keyword", native_keyword);
    }

    /// Resolve a symbol's structured components to a Var using the D7 order.
    ///
    /// A symbol with a namespace component resolves that component first as a
    /// current-namespace alias, then as a full namespace name, and looks up the
    /// local name in the target namespace. An unqualified symbol walks refer,
    /// namespace, core var, and core refer. Locals are not considered.
    pub fn resolve_parts(
        &self,
        namespace: ObjId,
        symbol_namespace: Option<&str>,
        name: &str,
    ) -> Option<ObjId> {
        if let Some(part) = symbol_namespace {
            let target = self
                .find_alias(namespace, part)
                .or_else(|| self.find_namespace(part))?;
            return self.find_var(target, name);
        }
        if let Some(var) = self.find_refer(namespace, name) {
            return Some(var);
        }
        if let Some(var) = self.find_var(namespace, name) {
            return Some(var);
        }
        // `langsam.core` is the base namespace: names it defines or refers are
        // the final fallback. Referring library facilities into core makes them
        // available unqualified everywhere (P14).
        if let Some(var) = self.find_var(self.core_namespace, name) {
            return Some(var);
        }
        self.find_refer(self.core_namespace, name)
    }

    /// Resolve an unqualified symbol name in `namespace`.
    pub fn resolve_var_in(&self, namespace: ObjId, name: &str) -> Option<ObjId> {
        self.resolve_parts(namespace, None, name)
    }

    /// Resolve an unqualified symbol name against the current namespace.
    pub fn resolve_var(&self, name: &str) -> Option<ObjId> {
        self.resolve_var_in(self.current_namespace, name)
    }

    /// Expand `form` one step when its head resolves to a macro (P7).
    pub fn try_macroexpand_1(&mut self, namespace: ObjId, form: Value) -> Result<Option<Value>> {
        let Some(items) = self.list_to_vec(form) else {
            return Ok(None);
        };
        let Some(head) = items.first().copied() else {
            return Ok(None);
        };
        let Some((symbol_namespace, name)) = self.symbol_parts(head) else {
            return Ok(None);
        };
        let symbol_namespace = symbol_namespace.map(str::to_string);
        let name = name.to_string();
        let Some(var) = self.resolve_parts(namespace, symbol_namespace.as_deref(), &name) else {
            return Ok(None);
        };
        if !self.var_is_macro(var) {
            return Ok(None);
        }
        let function = self.var_value(var);
        Ok(Some(self.call_value(function, &items[1..])?))
    }

    /// Expand `form` one step (returning it unchanged when not a macro call).
    pub fn macroexpand_1(&mut self, namespace: ObjId, form: Value) -> Result<Value> {
        Ok(self.try_macroexpand_1(namespace, form)?.unwrap_or(form))
    }

    /// Expand `form` repeatedly until its head is no longer a macro.
    pub fn macroexpand(&mut self, namespace: ObjId, form: Value) -> Result<Value> {
        let mut current = form;
        let mut steps = 0usize;
        while let Some(next) = self.try_macroexpand_1(namespace, current)? {
            current = next;
            steps += 1;
            if steps > MAX_MACRO_EXPANSIONS {
                return Err(Error::exception(
                    "syntax",
                    format!(
                        "macro expansion exceeded {MAX_MACRO_EXPANSIONS} steps (possible infinite recursion)"
                    ),
                ));
            }
        }
        Ok(current)
    }

    /// The sequence of elements of `value` (nil, list, or vector).
    pub(crate) fn sequence_items(&self, value: Value) -> Option<Vec<Value>> {
        match value {
            Value::Nil => Some(Vec::new()),
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) => Some(items.clone()),
                Object::Tuple(items) => Some(items.clone()),
                Object::Cons { .. } => self.list_to_vec(value),
                _ => None,
            },
            _ => None,
        }
    }

    /// The elements of any built-in iterable, in iteration order, or `None`
    /// when `value` cannot be iterated. This is the iterable counterpart of
    /// [`Self::sequence_items`]: it additionally covers strings (as `Char`s),
    /// buffers (as `Int`s), string/vector slices, and maps/structs (as
    /// `[key value]` tuples).
    pub(crate) fn iterable_items(&mut self, value: Value) -> Option<Vec<Value>> {
        match value {
            Value::Nil => Some(Vec::new()),
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) | Object::Tuple(items) => Some(items.clone()),
                Object::VectorSlice { base, start, end } => match self.heap.get(*base) {
                    Object::Vector(items) => Some(items[*start..*end].to_vec()),
                    _ => Some(Vec::new()),
                },
                Object::Cons { .. } => self.list_to_vec(value),
                Object::Map(map) | Object::Struct(map) => {
                    let entries = map.live_entries();
                    let mut items = Vec::with_capacity(entries.len());
                    for (key, entry) in entries {
                        items.push(self.alloc_tuple(vec![key, entry]));
                    }
                    Some(items)
                }
                Object::Buffer(bytes) => {
                    Some(bytes.iter().map(|byte| Value::int(*byte as i64)).collect())
                }
                Object::String(text) => Some(text.chars().map(Value::char).collect()),
                Object::StringSlice { base, start, end } => match self.heap.get(*base) {
                    Object::String(text) => Some(
                        text.chars()
                            .skip(*start)
                            .take(*end - *start)
                            .map(Value::char)
                            .collect(),
                    ),
                    _ => Some(Vec::new()),
                },
                _ => None,
            },
            _ => None,
        }
    }

    // ------------------------------------------------------------------
    // Collections (P8)
    // ------------------------------------------------------------------

    /// Allocate a mutable reference into a collection.
    pub(crate) fn alloc_reference(&mut self, collection: ObjId, key: Value) -> Value {
        let id = self.alloc_object(Object::Reference { collection, key });
        Value::object(id)
    }

    /// Allocate a shared vector view.
    pub(crate) fn alloc_vector_slice(&mut self, base: ObjId, start: usize, end: usize) -> Value {
        let id = self.alloc_object(Object::VectorSlice { base, start, end });
        Value::object(id)
    }

    /// Allocate a read-only string view (codepoint range).
    pub(crate) fn alloc_string_slice(&mut self, base: ObjId, start: usize, end: usize) -> Value {
        let id = self.alloc_object(Object::StringSlice { base, start, end });
        Value::object(id)
    }

    /// Allocate a snapshot iterator.
    pub(crate) fn alloc_iterator(&mut self, items: Vec<Value>) -> Value {
        let id = self.alloc_object(Object::Iterator {
            items,
            index: 0,
            consumed: false,
        });
        Value::object(id)
    }

    /// Hash a lookup key, treating a missing or failing `Hashable`
    /// implementation as "not present" (returns `None`).
    fn key_hash_for_lookup(&mut self, key: Value) -> Result<Option<u64>> {
        match self.hash_value(key) {
            Ok(hash) => Ok(Some(hash)),
            Err(err) if err.kind() == "hash" => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Public `(hash value)`: dispatch the `Hashable` protocol or a fixed
    /// built-in fast path, returning a `UInt`.
    ///
    /// The operation carries a per-call identity context so that cycles -
    /// including re-entry through a user implementation or a callback into
    /// `hash` - raise a `hash` error instead of looping.
    pub(crate) fn hash_value(&mut self, value: Value) -> Result<u64> {
        let top = self.hash_depth == 0;
        if top {
            self.hash_seen.clear();
        }
        self.hash_depth += 1;
        let result = self.hash_value_inner(value);
        self.hash_depth -= 1;
        if top {
            self.hash_seen.clear();
        }
        result
    }

    fn hash_error(&self, value: Value) -> Error {
        Error::exception(
            "hash",
            format!("no Hashable implementation for {}", self.type_name(value)),
        )
    }

    fn hash_value_inner(&mut self, value: Value) -> Result<u64> {
        if !self.is_builtin_type(value) {
            return self.hash_user_type(value);
        }
        match value {
            Value::Nil => Ok(hash_tag(0)),
            Value::Bool(b) => Ok(hash_mix(hash_tag(1), b as u64)),
            Value::Int(i) => Ok(hash_mix(hash_tag(2), i as u64)),
            Value::UInt(u) => Ok(hash_mix(hash_tag(3), u)),
            Value::Float(f) => {
                let bits = if f.is_nan() {
                    f64::NAN.to_bits()
                } else if f == 0.0 {
                    0.0f64.to_bits()
                } else {
                    f.to_bits()
                };
                Ok(hash_mix(hash_tag(4), bits))
            }
            Value::Char(c) => Ok(hash_mix(hash_tag(5), c as u32 as u64)),
            Value::Ref(id) => match self.heap.get(id) {
                Object::String(text) => Ok(hash_bytes(hash_tag(6), text.as_bytes())),
                Object::Cons { car, cdr } => {
                    let (car, cdr) = (*car, *cdr);
                    self.hash_composite(id, |this| {
                        Ok(hash_mix(
                            hash_tag(7),
                            hash_mix(this.hash_value(car)?, this.hash_value(cdr)?),
                        ))
                    })
                }
                Object::Tuple(items) => {
                    let items = items.clone();
                    self.hash_composite(id, |this| {
                        let mut hash = hash_mix(hash_tag(10), items.len() as u64);
                        for item in items {
                            hash = hash_mix(hash, this.hash_value(item)?);
                        }
                        Ok(hash)
                    })
                }
                Object::Struct(map) => {
                    let entries = map.live_entries();
                    let count = entries.len();
                    self.hash_composite(id, |this| {
                        let mut accumulator = 0u64;
                        for (key, item) in entries {
                            let pair = hash_mix(this.hash_value(key)?, this.hash_value(item)?);
                            accumulator = accumulator.wrapping_add(pair);
                        }
                        Ok(hash_mix(hash_mix(hash_tag(11), count as u64), accumulator))
                    })
                }
                // Opaque identity-equality built-ins keep identity hashes.
                Object::Symbol { .. }
                | Object::Keyword { .. }
                | Object::Function { .. }
                | Object::Native { .. }
                | Object::Type { .. }
                | Object::Protocol { .. }
                | Object::Method { .. }
                | Object::Namespace(_)
                | Object::Var(_)
                | Object::Exception { .. }
                | Object::StringSlice { .. }
                | Object::Iterator { .. }
                | Object::Foreign { .. } => Ok(hash_mix(hash_tag(9), id.index() as u64)),
                _ => Err(self.hash_error(value)),
            },
        }
    }

    /// Run `body` with `id` pushed onto the active-hash context, raising a
    /// `hash` error if `id` is already being hashed.
    fn hash_composite<F>(&mut self, id: ObjId, body: F) -> Result<u64>
    where
        F: FnOnce(&mut Self) -> Result<u64>,
    {
        if self.hash_seen.contains(&id) {
            return Err(Error::exception("hash", "cyclic structure in hash"));
        }
        self.hash_seen.push(id);
        let result = body(self);
        self.hash_seen.pop();
        result
    }

    /// Dispatch a user-defined `Hashable`/`hash` implementation.
    fn hash_user_type(&mut self, value: Value) -> Result<u64> {
        let Value::Ref(id) = value else {
            return Err(self.hash_error(value));
        };
        let Some(implementation) = self.extension_for("Hashable", "hash", value) else {
            return Err(self.hash_error(value));
        };
        if self.hash_seen.contains(&id) {
            return Err(Error::exception("hash", "cyclic structure in hash"));
        }
        self.hash_seen.push(id);
        let result = self.call_value(implementation, &[value]);
        self.hash_seen.pop();
        match result? {
            Value::UInt(u) => Ok(u),
            other => Err(Error::exception(
                "hash",
                format!(
                    "Hashable/hash must return a UInt, got {}",
                    self.type_name(other)
                ),
            )),
        }
    }

    /// Build a map from raw entries, indexing a promoted map with the
    /// protocol-aware hash.
    ///
    /// Keys that cannot be hashed fall back to identity so raw storage (the
    /// reader's syntax maps, copies of already-valid maps) never panics.
    /// Validated runtime maps always hash successfully.
    fn map_from_raw(&mut self, entries: Vec<(Value, Value)>) -> Map {
        if entries.len() <= INLINE_LIMIT {
            return Map::Small(entries);
        }
        Map::Promoted(PromotedMap::from_entries(entries, |key| {
            self.hash_value(key).unwrap_or_else(|_| identity_hash(key))
        }))
    }

    /// Find the entry matching `key` in a promoted map, consulting only the
    /// candidates sharing its hash and resolving collisions with the
    /// protocol-aware equality path (stored key as the left operand).
    fn find_in_promoted(
        &mut self,
        promoted: &PromotedMap,
        hash: u64,
        key: Value,
    ) -> Result<Option<usize>> {
        let candidates: Vec<(usize, Value)> = match promoted.index.get(&hash) {
            Some(indices) => indices
                .iter()
                .filter_map(|&index| {
                    promoted
                        .entries
                        .get(index)
                        .and_then(|slot| slot.as_ref())
                        .map(|(candidate, _)| (index, *candidate))
                })
                .collect(),
            None => return Ok(None),
        };
        for (index, candidate) in candidates {
            if self.equal_value(candidate, key)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    /// Look up `id` in a map or struct, treating a key that cannot be hashed as
    /// absent.
    fn map_lookup(&mut self, id: ObjId, key: Value) -> Result<Option<usize>> {
        let hash = match self.key_hash_for_lookup(key)? {
            Some(hash) => hash,
            None => return Ok(None),
        };
        let candidates: Vec<(usize, Value)> = match self.heap.get(id) {
            Object::Map(Map::Small(entries)) | Object::Struct(Map::Small(entries)) => entries
                .iter()
                .enumerate()
                .map(|(index, (candidate, _))| (index, *candidate))
                .collect(),
            Object::Map(Map::Promoted(promoted)) | Object::Struct(Map::Promoted(promoted)) => {
                match promoted.index.get(&hash) {
                    Some(indices) => indices
                        .iter()
                        .filter_map(|&index| {
                            promoted
                                .entries
                                .get(index)
                                .and_then(|slot| slot.as_ref())
                                .map(|(candidate, _)| (index, *candidate))
                        })
                        .collect(),
                    None => Vec::new(),
                }
            }
            _ => return Ok(None),
        };
        for (index, candidate) in candidates {
            if self.equal_value(candidate, key)? {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }

    /// Insert or update `key` in `map`, promoting once a new key overflows the
    /// inline limit. Every key is hashed; hash errors propagate.
    fn map_insert(&mut self, map: &mut Map, key: Value, value: Value) -> Result<()> {
        let hash = self.hash_value(key)?;
        match map {
            Map::Small(entries) => {
                let candidates: Vec<(usize, Value)> = entries
                    .iter()
                    .enumerate()
                    .map(|(index, (candidate, _))| (index, *candidate))
                    .collect();
                let mut existing = None;
                for (index, candidate) in candidates {
                    if self.equal_value(candidate, key)? {
                        existing = Some(index);
                        break;
                    }
                }
                if let Some(index) = existing {
                    entries[index].1 = value;
                } else if entries.len() < INLINE_LIMIT {
                    entries.push((key, value));
                } else {
                    let mut all = std::mem::take(entries);
                    all.push((key, value));
                    *map = self.map_from_raw(all);
                }
                Ok(())
            }
            Map::Promoted(promoted) => {
                if let Some(index) = self.find_in_promoted(promoted, hash, key)? {
                    if let Some(slot) = promoted.entries[index].as_mut() {
                        slot.1 = value;
                    }
                } else {
                    promoted.insert_new(hash, key, value);
                }
                Ok(())
            }
        }
    }

    fn map_get_value(&mut self, id: ObjId, key: Value) -> Result<Option<Value>> {
        let index = self.map_lookup(id, key)?;
        match (index, self.heap.get(id)) {
            (Some(index), Object::Map(map) | Object::Struct(map)) => Ok(map.value_at(index)),
            _ => Ok(None),
        }
    }

    fn map_contains_key(&mut self, id: ObjId, key: Value) -> Result<bool> {
        Ok(self.map_lookup(id, key)?.is_some())
    }

    fn map_put(&mut self, id: ObjId, key: Value, value: Value) -> Result<Value> {
        let mut map = match self.heap.get_mut(id) {
            Object::Map(map) => std::mem::replace(map, Map::empty()),
            _ => return Ok(value),
        };
        let result = self.map_insert(&mut map, key, value);
        if let Object::Map(slot) = self.heap.get_mut(id) {
            *slot = map;
        }
        result?;
        Ok(value)
    }

    fn map_del(&mut self, id: ObjId, key: Value) -> Result<Value> {
        if self.key_hash_for_lookup(key)?.is_none() {
            return Ok(Value::NIL);
        }
        let mut map = match self.heap.get_mut(id) {
            Object::Map(map) => std::mem::replace(map, Map::empty()),
            _ => return Ok(Value::NIL),
        };
        let result = self.map_delete(&mut map, key);
        if let Object::Map(slot) = self.heap.get_mut(id) {
            *slot = map;
        }
        result
    }

    /// Remove `key` from `map`, compacting a small map and tombstoning a
    /// promoted one.
    fn map_delete(&mut self, map: &mut Map, key: Value) -> Result<Value> {
        match map {
            Map::Small(entries) => {
                let candidates: Vec<(usize, Value)> = entries
                    .iter()
                    .enumerate()
                    .map(|(index, (candidate, _))| (index, *candidate))
                    .collect();
                let mut existing = None;
                for (index, candidate) in candidates {
                    if self.equal_value(candidate, key)? {
                        existing = Some(index);
                        break;
                    }
                }
                Ok(existing
                    .map(|index| entries.remove(index).1)
                    .unwrap_or(Value::NIL))
            }
            Map::Promoted(promoted) => {
                let hash = self.hash_value(key)?;
                if let Some(index) = self.find_in_promoted(promoted, hash, key)? {
                    let value = promoted.entries[index]
                        .take()
                        .map(|(_, value)| value)
                        .unwrap_or(Value::NIL);
                    if let Some(bucket) = promoted.index.get_mut(&hash) {
                        bucket.retain(|&candidate| candidate != index);
                        if bucket.is_empty() {
                            promoted.index.remove(&hash);
                        }
                    }
                    promoted.live -= 1;
                    Ok(value)
                } else {
                    Ok(Value::NIL)
                }
            }
        }
    }

    /// Normalize a possibly-negative index against `len`.
    fn immutable_error(what: &'static str) -> Error {
        Error::exception(what, "cannot mutate an immutable collection")
    }

    fn normalize_index(len: usize, index: i64, what: &str) -> Result<usize> {
        let normalized = if index < 0 { index + len as i64 } else { index };
        if normalized < 0 || normalized as usize >= len {
            return Err(Error::exception(
                "get",
                format!(
                    "{what} index {index} out of range (0..{})",
                    len.saturating_sub(1)
                ),
            ));
        }
        Ok(normalized as usize)
    }

    fn as_index(&self, value: Value, what: &str) -> Result<i64> {
        match value {
            Value::Int(i) => Ok(i),
            other => Err(Error::exception(
                "get",
                format!("attempt to index {what} with {}", self.type_name(other)),
            )),
        }
    }

    /// The number of elements of a collection.
    fn value_len(&self, value: Value) -> Result<usize> {
        match value {
            Value::Nil => Ok(0),
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) => Ok(items.len()),
                Object::Tuple(items) => Ok(items.len()),
                Object::Map(map) => Ok(map.len()),
                Object::Struct(map) => Ok(map.len()),
                Object::Buffer(bytes) => Ok(bytes.len()),
                Object::String(text) => Ok(text.chars().count()),
                Object::VectorSlice { start, end, .. } => Ok(end - start),
                Object::StringSlice { start, end, .. } => Ok(end - start),
                Object::Record { fields, .. } => Ok(fields.len()),
                Object::Cons { .. } => self
                    .sequence_len(value)
                    .ok_or_else(|| Error::exception("len", "len expects a proper list")),
                other => Err(Error::exception(
                    "len",
                    format!("len expects a collection, got {}", other.kind()),
                )),
            },
            other => Err(Error::exception(
                "len",
                format!("len expects a collection, got {}", self.type_name(other)),
            )),
        }
    }

    /// `(get collection key)`.
    pub(crate) fn collection_get(&mut self, collection: Value, key: Value) -> Result<Value> {
        let Value::Ref(id) = collection else {
            if collection == Value::Nil {
                return Ok(Value::NIL);
            }
            return Err(Error::exception(
                "get",
                format!("cannot index a {}", self.type_name(collection)),
            ));
        };
        match self.heap.get(id).kind() {
            "Vector" | "Tuple" => {
                let (items, what) = match self.heap.get(id) {
                    Object::Vector(items) => (items.clone(), "Vector"),
                    Object::Tuple(items) => (items.clone(), "Tuple"),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, what)?;
                let index = Self::normalize_index(items.len(), index, what)?;
                Ok(items[index])
            }
            "VectorSlice" => {
                let (base, start, end) = match self.heap.get(id) {
                    Object::VectorSlice { base, start, end } => (*base, *start, *end),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, "VectorSlice")?;
                let index = Self::normalize_index(end - start, index, "VectorSlice")?;
                match self.heap.get(base) {
                    Object::Vector(items) => Ok(items[start + index]),
                    _ => Ok(Value::NIL),
                }
            }
            "Map" | "Struct" => Ok(self.map_get_value(id, key)?.unwrap_or(Value::NIL)),
            "String" => {
                let text = match self.heap.get(id) {
                    Object::String(text) => text.clone(),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, "String")?;
                let count = text.chars().count();
                let index = Self::normalize_index(count, index, "String")?;
                Ok(text
                    .chars()
                    .nth(index)
                    .map(Value::char)
                    .unwrap_or(Value::NIL))
            }
            "StringSlice" => {
                let (base, start, end) = match self.heap.get(id) {
                    Object::StringSlice { base, start, end } => (*base, *start, *end),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, "StringSlice")?;
                let index = Self::normalize_index(end - start, index, "StringSlice")?;
                match self.heap.get(base) {
                    Object::String(text) => Ok(text
                        .chars()
                        .nth(start + index)
                        .map(Value::char)
                        .unwrap_or(Value::NIL)),
                    _ => Ok(Value::NIL),
                }
            }
            "Buffer" => {
                let bytes = match self.heap.get(id) {
                    Object::Buffer(bytes) => bytes.clone(),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, "Buffer")?;
                let index = Self::normalize_index(bytes.len(), index, "Buffer")?;
                Ok(Value::int(bytes[index] as i64))
            }
            "Record" => {
                let (descriptor, fields) = match self.heap.get(id) {
                    Object::Record { descriptor, fields } => (*descriptor, fields.clone()),
                    _ => unreachable!(),
                };
                Ok(match self.record_field_index(descriptor, key) {
                    Some(index) => fields[index],
                    None => Value::NIL,
                })
            }
            other => Err(Error::exception("get", format!("cannot index a {other}"))),
        }
    }

    /// `(contains? collection key)`.
    fn collection_contains(&mut self, collection: Value, key: Value) -> Result<bool> {
        let Value::Ref(id) = collection else {
            return Ok(false);
        };
        match self.heap.get(id).kind() {
            "Vector" | "Tuple" => {
                let len = match self.heap.get(id) {
                    Object::Vector(items) | Object::Tuple(items) => items.len(),
                    _ => unreachable!(),
                };
                Ok(match key {
                    Value::Int(i) => {
                        let normalized = if i < 0 { i + len as i64 } else { i };
                        normalized >= 0 && (normalized as usize) < len
                    }
                    _ => false,
                })
            }
            "Map" | "Struct" => self.map_contains_key(id, key),
            "Buffer" => {
                let len = match self.heap.get(id) {
                    Object::Buffer(bytes) => bytes.len(),
                    _ => unreachable!(),
                };
                Ok(matches!(key, Value::Int(i) if i >= 0 && (i as usize) < len))
            }
            "String" => {
                let count = match self.heap.get(id) {
                    Object::String(text) => text.chars().count(),
                    _ => unreachable!(),
                };
                Ok(matches!(key, Value::Int(i) if {
                    let n = if i < 0 { i + count as i64 } else { i };
                    n >= 0 && (n as usize) < count
                }))
            }
            "VectorSlice" => {
                let (start, end) = match self.heap.get(id) {
                    Object::VectorSlice { start, end, .. } => (*start, *end),
                    _ => unreachable!(),
                };
                Ok(matches!(key, Value::Int(i) if {
                    let n = if i < 0 { i + (end - start) as i64 } else { i };
                    n >= 0 && (n as usize) < end - start
                }))
            }
            "StringSlice" => {
                let (start, end) = match self.heap.get(id) {
                    Object::StringSlice { start, end, .. } => (*start, *end),
                    _ => unreachable!(),
                };
                Ok(matches!(key, Value::Int(i) if {
                    let n = if i < 0 { i + (end - start) as i64 } else { i };
                    n >= 0 && (n as usize) < end - start
                }))
            }
            "Record" => {
                let descriptor = match self.heap.get(id) {
                    Object::Record { descriptor, .. } => *descriptor,
                    _ => unreachable!(),
                };
                Ok(self.record_field_index(descriptor, key).is_some())
            }
            _ => Ok(false),
        }
    }

    /// `(put! collection key value)`.
    fn collection_put(&mut self, collection: Value, key: Value, value: Value) -> Result<Value> {
        let Value::Ref(id) = collection else {
            return Err(Error::exception(
                "put",
                format!("cannot put! into a {}", self.type_name(collection)),
            ));
        };
        match self.heap.get(id) {
            Object::Vector(items) => {
                let index = self.as_index(key, "Vector")?;
                let index = Self::normalize_index(items.len(), index, "Vector")?;
                if let Object::Vector(items) = self.heap.get_mut(id) {
                    items[index] = value;
                }
                Ok(value)
            }
            Object::VectorSlice { base, start, end } => {
                let index = self.as_index(key, "VectorSlice")?;
                let index = Self::normalize_index(end - start, index, "VectorSlice")?;
                let base = *base;
                let start = *start;
                if let Object::Vector(items) = self.heap.get_mut(base) {
                    items[start + index] = value;
                }
                Ok(value)
            }
            Object::Map(_) => self.map_put(id, key, value),
            Object::Tuple(_) | Object::Struct(_) => Err(Self::immutable_error("put")),
            Object::Buffer(bytes) => {
                let index = self.as_index(key, "Buffer")?;
                let index = Self::normalize_index(bytes.len(), index, "Buffer")?;
                let byte = match value {
                    Value::Int(i) if (0..=255).contains(&i) => i as u8,
                    _ => {
                        return Err(Error::exception(
                            "put",
                            "buffer elements must be integers in 0..255",
                        ))
                    }
                };
                if let Object::Buffer(bytes) = self.heap.get_mut(id) {
                    bytes[index] = byte;
                }
                Ok(value)
            }
            Object::Record { descriptor, .. } => {
                let descriptor = *descriptor;
                match self.record_field_index(descriptor, key) {
                    Some(index) => {
                        if let Object::Record { fields, .. } = self.heap.get_mut(id) {
                            fields[index] = value;
                        }
                        Ok(value)
                    }
                    None => Err(Error::exception(
                        "put",
                        "records have a fixed set of fields",
                    )),
                }
            }
            other => Err(Error::exception(
                "put",
                format!("cannot put! into a {}", other.kind()),
            )),
        }
    }

    /// `(del! collection key)`.
    fn collection_del(&mut self, collection: Value, key: Value) -> Result<Value> {
        let Value::Ref(id) = collection else {
            return Err(Error::exception(
                "del",
                format!("cannot del! from a {}", self.type_name(collection)),
            ));
        };
        match self.heap.get(id) {
            Object::Map(_) => self.map_del(id, key),
            Object::Tuple(_) | Object::Struct(_) => Err(Self::immutable_error("del")),
            Object::Vector(items) => {
                let index = self.as_index(key, "Vector")?;
                let index = Self::normalize_index(items.len(), index, "Vector")?;
                if let Object::Vector(items) = self.heap.get_mut(id) {
                    Ok(items.remove(index))
                } else {
                    Ok(Value::NIL)
                }
            }
            other => Err(Error::exception(
                "del",
                format!("cannot del! from a {}", other.kind()),
            )),
        }
    }

    /// `(gep collection key)`: a live reference, or `nil` when missing.
    fn collection_gep(&mut self, collection: Value, key: Value) -> Result<Value> {
        let Value::Ref(id) = collection else {
            return Err(Error::exception(
                "gep",
                format!(
                    "gep expects a Map or Vector, got {}",
                    self.type_name(collection)
                ),
            ));
        };
        match self.heap.get(id).kind() {
            "Map" => {
                if self.map_lookup(id, key)?.is_some() {
                    Ok(self.alloc_reference(id, key))
                } else {
                    Ok(Value::NIL)
                }
            }
            "Vector" => {
                let len = match self.heap.get(id) {
                    Object::Vector(items) => items.len(),
                    _ => unreachable!(),
                };
                let index = self.as_index(key, "Vector")?;
                match Self::normalize_index(len, index, "Vector") {
                    Ok(_) => Ok(self.alloc_reference(id, Value::int(index))),
                    Err(_) => Ok(Value::NIL),
                }
            }
            "Tuple" | "Struct" => Err(Self::immutable_error("gep")),
            other => Err(Error::exception(
                "gep",
                format!("gep expects a Map or Vector, got {other}"),
            )),
        }
    }

    /// Write `value` through a reference, returning the value.
    fn reference_set(&mut self, reference: Value, value: Value) -> Result<Value> {
        let Value::Ref(id) = reference else {
            return Err(Error::exception(
                "set-ref",
                format!(
                    "set-ref! expects a Reference, got {}",
                    self.type_name(reference)
                ),
            ));
        };
        let (collection, key) = match self.heap.get(id) {
            Object::Reference { collection, key } => (*collection, *key),
            other => {
                return Err(Error::exception(
                    "set-ref",
                    format!("set-ref! expects a Reference, got {}", other.kind()),
                ))
            }
        };
        self.collection_put(Value::object(collection), key, value)
    }

    /// `(slice collection start end?)`.
    fn collection_slice(
        &mut self,
        collection: Value,
        start: i64,
        end: Option<i64>,
    ) -> Result<Value> {
        let Value::Ref(id) = collection else {
            return Err(Error::exception(
                "slice",
                format!(
                    "slice expects a Vector or String, got {}",
                    self.type_name(collection)
                ),
            ));
        };
        match self.heap.get(id) {
            Object::Vector(items) => {
                let (s, e) = Self::normalize_range(items.len(), start, end, "slice")?;
                Ok(self.alloc_vector_slice(id, s, e))
            }
            Object::Tuple(items) => {
                let (s, e) = Self::normalize_range(items.len(), start, end, "slice")?;
                Ok(self.alloc_tuple(items[s..e].to_vec()))
            }
            Object::VectorSlice {
                base,
                start: bs,
                end: be,
            } => {
                let (base, bs) = (*base, *bs);
                let (s, e) = Self::normalize_range(be - bs, start, end, "slice")?;
                Ok(self.alloc_vector_slice(base, bs + s, bs + e))
            }
            Object::String(text) => {
                let count = text.chars().count();
                let (s, e) = Self::normalize_range(count, start, end, "slice")?;
                Ok(self.alloc_string_slice(id, s, e))
            }
            Object::StringSlice {
                base,
                start: bs,
                end: be,
            } => {
                let (base, bs) = (*base, *bs);
                let (s, e) = Self::normalize_range(be - bs, start, end, "slice")?;
                Ok(self.alloc_string_slice(base, bs + s, bs + e))
            }
            other => Err(Error::exception(
                "slice",
                format!("slice expects a Vector or String, got {}", other.kind()),
            )),
        }
    }

    fn normalize_range(
        len: usize,
        start: i64,
        end: Option<i64>,
        what: &'static str,
    ) -> Result<(usize, usize)> {
        let start = if start < 0 { start + len as i64 } else { start };
        let end = match end {
            Some(e) if e < 0 => e + len as i64,
            Some(e) => e,
            None => len as i64,
        };
        if start < 0 || start > len as i64 {
            return Err(Error::exception(
                what,
                format!("{what} start {start} out of range (0..{len})"),
            ));
        }
        if end < 0 || end > len as i64 {
            return Err(Error::exception(
                what,
                format!("{what} end {end} out of range (0..{len})"),
            ));
        }
        if end < start {
            return Err(Error::exception(
                what,
                format!("{what} end {end} is before start {start}"),
            ));
        }
        Ok((start as usize, end as usize))
    }

    /// Shallow copy: a new collection sharing element values.
    fn shallow_copy(&mut self, value: Value) -> Value {
        let Value::Ref(id) = value else {
            return value;
        };
        match self.heap.get(id) {
            Object::Vector(items) => {
                let items = items.clone();
                self.alloc_vector(items)
            }
            Object::Tuple(items) => {
                let items = items.clone();
                self.alloc_tuple(items)
            }
            Object::Map(map) => {
                let entries = map.live_entries();
                self.alloc_map(entries)
            }
            Object::Struct(map) => {
                let entries = map.live_entries();
                self.alloc_struct(entries)
            }
            Object::Buffer(bytes) => {
                let bytes = bytes.clone();
                self.alloc_buffer(bytes)
            }
            Object::Cons { .. } => {
                let items = self.list_to_vec(value).unwrap_or_default();
                let mut result = Value::NIL;
                for item in items.into_iter().rev() {
                    result = self.alloc_cons(item, result);
                }
                result
            }
            _ => value,
        }
    }

    /// Deep copy, rejecting cycles with a `copy` error.
    fn deep_copy(&mut self, value: Value) -> Result<Value> {
        let mut seen = Vec::new();
        self.deep_copy_inner(value, &mut seen)
    }

    fn deep_copy_inner(&mut self, value: Value, seen: &mut Vec<ObjId>) -> Result<Value> {
        let Value::Ref(id) = value else {
            return Ok(value);
        };
        if seen.contains(&id) {
            return Err(Error::exception(
                "copy",
                "cannot deepcopy a cyclic structure",
            ));
        }
        match self.heap.get(id) {
            Object::Cons { .. } => {
                let mut items = Vec::new();
                let mut current = value;
                let tail = loop {
                    match current {
                        Value::Nil => break Value::NIL,
                        Value::Ref(cid) => match self.heap.get(cid) {
                            Object::Cons { car, cdr } => {
                                if seen.contains(&cid) {
                                    return Err(Error::exception(
                                        "copy",
                                        "cannot deepcopy a cyclic structure",
                                    ));
                                }
                                seen.push(cid);
                                items.push(*car);
                                current = *cdr;
                            }
                            _ => break current,
                        },
                        _ => break current,
                    }
                };
                let tail = self.deep_copy_inner(tail, seen)?;
                let mut result = tail;
                for item in items.into_iter().rev() {
                    let item = self.deep_copy_inner(item, seen)?;
                    result = self.alloc_cons(item, result);
                }
                Ok(result)
            }
            Object::Vector(items) => {
                seen.push(id);
                let items = items.clone();
                let mut copied = Vec::with_capacity(items.len());
                for item in items {
                    copied.push(self.deep_copy_inner(item, seen)?);
                }
                seen.pop();
                Ok(self.alloc_vector(copied))
            }
            Object::Tuple(items) => {
                seen.push(id);
                let items = items.clone();
                let mut copied = Vec::with_capacity(items.len());
                for item in items {
                    copied.push(self.deep_copy_inner(item, seen)?);
                }
                seen.pop();
                Ok(self.alloc_tuple(copied))
            }
            Object::Map(map) => {
                seen.push(id);
                let entries = map.live_entries();
                let mut copied = Vec::with_capacity(entries.len());
                for (key, item) in entries {
                    let key = self.deep_copy_inner(key, seen)?;
                    let item = self.deep_copy_inner(item, seen)?;
                    copied.push((key, item));
                }
                seen.pop();
                Ok(self.alloc_map(copied))
            }
            Object::Struct(map) => {
                seen.push(id);
                let entries = map.live_entries();
                let mut copied = Vec::with_capacity(entries.len());
                for (key, item) in entries {
                    let key = self.deep_copy_inner(key, seen)?;
                    let item = self.deep_copy_inner(item, seen)?;
                    copied.push((key, item));
                }
                seen.pop();
                Ok(self.alloc_struct(copied))
            }
            Object::Buffer(bytes) => {
                let bytes = bytes.clone();
                Ok(self.alloc_buffer(bytes))
            }
            _ => Ok(value),
        }
    }

    /// Build a snapshot iterator over a collection, or `nil` when empty.
    fn make_iterator(&mut self, collection: Value) -> Result<Value> {
        let items = self.iterable_items(collection).ok_or_else(|| {
            if let Value::Ref(id) = collection {
                if matches!(self.heap.get(id), Object::Cons { .. }) {
                    return Error::exception("iter", "cannot iterate an improper list");
                }
            }
            Error::exception(
                "iter",
                format!("cannot iterate a {}", self.type_name(collection)),
            )
        })?;
        if items.is_empty() {
            Ok(Value::NIL)
        } else {
            Ok(self.alloc_iterator(items))
        }
    }

    /// `(deref x)`: iterator element, reference value, a cons cell's cdr, an
    /// exception payload, or a Var's root value.
    fn deref_value(&mut self, value: Value) -> Result<Value> {
        let Value::Ref(id) = value else {
            return Err(Error::exception(
                "deref",
                format!("cannot deref a {}", self.type_name(value)),
            ));
        };
        match self.heap.get(id).kind() {
            "Iterator" => {
                let (items, index, consumed) = match self.heap.get(id) {
                    Object::Iterator {
                        items,
                        index,
                        consumed,
                    } => (items.clone(), *index, *consumed),
                    _ => unreachable!(),
                };
                if consumed || index >= items.len() {
                    Err(Error::exception(
                        "deref",
                        "attempt to deref a consumed iterator",
                    ))
                } else {
                    Ok(items[index])
                }
            }
            "Reference" => {
                let (collection, key) = match self.heap.get(id) {
                    Object::Reference { collection, key } => (*collection, *key),
                    _ => unreachable!(),
                };
                self.collection_get(Value::object(collection), key)
            }
            "Cons" => {
                let cdr = match self.heap.get(id) {
                    Object::Cons { cdr, .. } => *cdr,
                    _ => unreachable!(),
                };
                Ok(cdr)
            }
            "Exception" => {
                let payload = match self.heap.get(id) {
                    Object::Exception { payload } => *payload,
                    _ => unreachable!(),
                };
                Ok(payload)
            }
            "Var" => {
                let root = match self.heap.get(id) {
                    Object::Var(var) => var.root,
                    _ => unreachable!(),
                };
                Ok(root)
            }
            other => Err(Error::exception("deref", format!("cannot deref a {other}"))),
        }
    }

    /// `(next it)`: advance an iterator, returning it or `nil` when done.
    fn next_iterator(&mut self, value: Value) -> Result<Value> {
        let Value::Ref(id) = value else {
            return Err(Error::exception(
                "next",
                format!("cannot advance a {}", self.type_name(value)),
            ));
        };
        match self.heap.get_mut(id) {
            Object::Iterator {
                items,
                index,
                consumed,
            } => {
                if *consumed {
                    return Err(Error::exception(
                        "next",
                        "attempt to advance a consumed iterator",
                    ));
                }
                *index += 1;
                if *index >= items.len() {
                    *consumed = true;
                    Ok(Value::NIL)
                } else {
                    Ok(value)
                }
            }
            other => Err(Error::exception(
                "next",
                format!("cannot advance a {}", other.kind()),
            )),
        }
    }

    /// Invoke a map, vector, or keyword as a function (P8).
    fn invoke_value(&mut self, callee: Value, args: &[Value]) -> Result<Value> {
        if let Value::Ref(id) = callee {
            match self.heap.get(id) {
                Object::Keyword { .. } => {
                    if args.len() != 1 {
                        return Err(arity_error(1, args.len()));
                    }
                    return self.collection_get(args[0], callee);
                }
                Object::Map(_) => {
                    if args.len() != 1 {
                        return Err(arity_error(1, args.len()));
                    }
                    return self.collection_get(callee, args[0]);
                }
                Object::Struct(_) => {
                    if args.len() != 1 {
                        return Err(arity_error(1, args.len()));
                    }
                    return self.collection_get(callee, args[0]);
                }
                Object::Vector(_) | Object::Tuple(_) | Object::VectorSlice { .. } => {
                    if args.len() != 1 {
                        return Err(arity_error(1, args.len()));
                    }
                    return self.collection_get(callee, args[0]);
                }
                Object::Method { protocol, name } => {
                    let protocol = *protocol;
                    let name = name.to_string();
                    if args.is_empty() {
                        return Err(arity_error_min(1, args.len()));
                    }
                    let method = self.alloc_symbol(&name);
                    return self.dispatch_method(protocol, method, args[0], &args[1..]);
                }
                Object::Type { .. } => {
                    if args.len() != 1 {
                        return Err(arity_error(1, args.len()));
                    }
                    return self.type_new(id, args[0]);
                }
                _ => {}
            }
        }
        if let Some(result) = self.try_extension("Invokable", "invoke", callee, args)? {
            return Ok(result);
        }
        Err(Error::exception(
            "invoke",
            format!("cannot call a {}", self.type_name(callee)),
        ))
    }

    // ------------------------------------------------------------------
    // Upvalues
    // ------------------------------------------------------------------

    fn find_or_create_upvalue(&mut self, index: usize) -> UpvalueRef {
        for upvalue in &self.open_upvalues {
            if let UpvalueState::Open(open) = upvalue.borrow().state {
                if open == index {
                    return Rc::clone(upvalue);
                }
            }
        }
        let upvalue = Rc::new(RefCell::new(Upvalue::open(index)));
        self.open_upvalues.push(Rc::clone(&upvalue));
        upvalue
    }

    fn close_upvalues(&mut self, threshold: usize) {
        let open = std::mem::take(&mut self.open_upvalues);
        let mut remaining = Vec::with_capacity(open.len());
        for upvalue in open {
            let index = match upvalue.borrow().state {
                UpvalueState::Open(index) => index,
                UpvalueState::Closed(_) => continue,
            };
            if index >= threshold {
                let value = self.stack[index];
                *upvalue.borrow_mut() = Upvalue::closed(value);
            } else {
                remaining.push(upvalue);
            }
        }
        self.open_upvalues = remaining;
    }

    // ------------------------------------------------------------------
    // Heap access and inspection
    // ------------------------------------------------------------------

    /// Borrow an object by handle.
    #[allow(dead_code)]
    pub(crate) fn obj(&self, id: ObjId) -> &Object {
        self.heap.get(id)
    }

    /// Mutably borrow an object by handle.
    #[allow(dead_code)]
    pub(crate) fn obj_mut(&mut self, id: ObjId) -> &mut Object {
        self.heap.get_mut(id)
    }

    /// The `(namespace, local name)` components of a symbol value.
    pub(crate) fn symbol_parts(&self, value: Value) -> Option<(Option<&str>, &str)> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Symbol { namespace, name } => {
                    Some((namespace.as_ref().map(|ns| ns.as_str()), name.as_str()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The `(namespace, local name)` components of a keyword value.
    pub(crate) fn keyword_parts(&self, value: Value) -> Option<(Option<&str>, &str)> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Keyword { namespace, name } => {
                    Some((namespace.as_ref().map(|ns| ns.as_str()), name.as_str()))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The local name of an *unqualified* symbol, or `None` if it is qualified
    /// or not a symbol. Use [`Self::symbol_parts`] for a qualified symbol's
    /// local name and namespace components.
    pub(crate) fn unqualified_symbol_name(&self, value: Value) -> Option<&str> {
        match self.symbol_parts(value) {
            Some((None, name)) => Some(name),
            _ => None,
        }
    }

    /// The local name of an *unqualified* keyword, or `None` if it is qualified
    /// or not a keyword. Use [`Self::keyword_parts`] for a qualified keyword's
    /// local name and namespace components.
    pub(crate) fn unqualified_keyword_name(&self, value: Value) -> Option<&str> {
        match self.keyword_parts(value) {
            Some((None, name)) => Some(name),
            _ => None,
        }
    }

    /// The elements of a proper list, or `None` if `value` is not a proper list.
    pub(crate) fn list_to_vec(&self, value: Value) -> Option<Vec<Value>> {
        let mut items = Vec::new();
        let mut current = value;
        loop {
            match current {
                Value::Nil => return Some(items),
                Value::Ref(id) => match self.heap.get(id) {
                    Object::Cons { car, cdr } => {
                        items.push(*car);
                        current = *cdr;
                    }
                    _ => return None,
                },
                _ => return None,
            }
        }
    }

    /// A copy of a vector's or tuple's elements.
    pub(crate) fn vector_items(&self, id: ObjId) -> Option<Vec<Value>> {
        match self.heap.get(id) {
            Object::Vector(items) | Object::Tuple(items) => Some(items.clone()),
            _ => None,
        }
    }

    /// A copy of a map's or struct's live entries.
    pub(crate) fn map_entries(&self, id: ObjId) -> Option<Vec<(Value, Value)>> {
        match self.heap.get(id) {
            Object::Map(map) | Object::Struct(map) => Some(map.live_entries()),
            _ => None,
        }
    }

    /// Structural equality (`=`): immediates by value, strings/buffers by
    /// content, lists/vectors/maps structurally. Cycles raise (D2).
    pub(crate) fn equal(&mut self, a: Value, b: Value) -> Result<bool> {
        let mut seen = Vec::new();
        self.equal_inner(a, b, &mut seen)
    }

    /// Structural equality with protocol-aware recursion. Heap borrows are
    /// released before any user `Equatable` dispatch by copying the values
    /// being compared.
    fn equal_inner(&mut self, a: Value, b: Value, seen: &mut Vec<(ObjId, ObjId)>) -> Result<bool> {
        if a == b {
            return Ok(true);
        }
        let (Value::Ref(x), Value::Ref(y)) = (a, b) else {
            return Ok(false);
        };
        if seen.iter().any(|&(sx, sy)| sx == x && sy == y) {
            return Err(Error::exception(
                "cycle",
                "cyclic structure in = comparison",
            ));
        }
        match (self.heap.get(x).kind(), self.heap.get(y).kind()) {
            ("String", "String") => {
                let (sx, sy) = match (self.heap.get(x), self.heap.get(y)) {
                    (Object::String(sx), Object::String(sy)) => (sx.clone(), sy.clone()),
                    _ => unreachable!(),
                };
                Ok(sx == sy)
            }
            ("Buffer", "Buffer") => {
                let (bx, by) = match (self.heap.get(x), self.heap.get(y)) {
                    (Object::Buffer(bx), Object::Buffer(by)) => (bx.clone(), by.clone()),
                    _ => unreachable!(),
                };
                Ok(bx == by)
            }
            ("Cons", "Cons") => {
                let (ax, ad) = match self.heap.get(x) {
                    Object::Cons { car, cdr } => (*car, *cdr),
                    _ => unreachable!(),
                };
                let (bx, bd) = match self.heap.get(y) {
                    Object::Cons { car, cdr } => (*car, *cdr),
                    _ => unreachable!(),
                };
                seen.push((x, y));
                let result =
                    self.equal_element(ax, bx, seen)? && self.equal_element(ad, bd, seen)?;
                seen.pop();
                Ok(result)
            }
            ("Vector", "Vector") | ("Tuple", "Tuple") => {
                let vx = self.sequence_items(Value::object(x)).unwrap_or_default();
                let vy = self.sequence_items(Value::object(y)).unwrap_or_default();
                if vx.len() != vy.len() {
                    return Ok(false);
                }
                seen.push((x, y));
                let mut result = true;
                for (ix, iy) in vx.iter().zip(vy.iter()) {
                    if !self.equal_element(*ix, *iy, seen)? {
                        result = false;
                        break;
                    }
                }
                seen.pop();
                Ok(result)
            }
            ("Map", "Map") | ("Struct", "Struct") => {
                let mx = match self.heap.get(x) {
                    Object::Map(map) | Object::Struct(map) => map.live_entries(),
                    _ => unreachable!(),
                };
                let my = match self.heap.get(y) {
                    Object::Map(map) | Object::Struct(map) => map.live_entries(),
                    _ => unreachable!(),
                };
                if mx.len() != my.len() {
                    return Ok(false);
                }
                seen.push((x, y));
                let mut result = true;
                for (kx, vx) in mx {
                    let mut found = None;
                    for (ky, vy) in &my {
                        if self.equal_element(*ky, kx, seen)? {
                            found = Some(*vy);
                            break;
                        }
                    }
                    match found {
                        Some(vy) => {
                            if !self.equal_element(vx, vy, seen)? {
                                result = false;
                                break;
                            }
                        }
                        None => {
                            result = false;
                            break;
                        }
                    }
                }
                seen.pop();
                Ok(result)
            }
            ("Record", "Record") => {
                let (dx, fx) = match self.heap.get(x) {
                    Object::Record { descriptor, fields } => (*descriptor, fields.clone()),
                    _ => unreachable!(),
                };
                let (dy, fy) = match self.heap.get(y) {
                    Object::Record { descriptor, fields } => (*descriptor, fields.clone()),
                    _ => unreachable!(),
                };
                if dx != dy || fx.len() != fy.len() {
                    return Ok(false);
                }
                seen.push((x, y));
                let mut result = true;
                for (left, right) in fx.iter().zip(fy.iter()) {
                    if !self.equal_element(*left, *right, seen)? {
                        result = false;
                        break;
                    }
                }
                seen.pop();
                Ok(result)
            }
            _ => Ok(false),
        }
    }

    /// `isa?` used by type-head patterns (P6/P11): accepts a type descriptor,
    /// a symbol naming a type, or a bare type name.
    pub(crate) fn isa(&self, value: Value, type_value: Value) -> bool {
        if let Value::Ref(id) = type_value {
            if matches!(self.heap.get(id), Object::Type { .. }) {
                return self.isa_type(value, type_value);
            }
        }
        match self.symbol_parts(type_value) {
            Some((symbol_namespace, name)) => {
                if let Some(var) =
                    self.resolve_parts(self.current_namespace, symbol_namespace, name)
                {
                    let resolved = self.var_value(var);
                    if let Value::Ref(id) = resolved {
                        if matches!(self.heap.get(id), Object::Type { .. }) {
                            return self.isa_type(value, resolved);
                        }
                    }
                }
                self.type_name(value) == name
            }
            None => false,
        }
    }

    /// The length of a sequential value (`nil`, a proper list, or a vector).
    fn sequence_len(&self, value: Value) -> Option<usize> {
        match value {
            Value::Nil => Some(0),
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) => Some(items.len()),
                Object::Tuple(items) => Some(items.len()),
                Object::Cons { .. } => {
                    let mut count = 0;
                    let mut current = value;
                    loop {
                        match current {
                            Value::Nil => return Some(count),
                            Value::Ref(id) => match self.heap.get(id) {
                                Object::Cons { cdr, .. } => {
                                    count += 1;
                                    current = *cdr;
                                }
                                _ => return None,
                            },
                            _ => return None,
                        }
                    }
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// The 0-based element of a sequential value.
    fn sequence_elem(&self, value: Value, index: usize) -> Option<Value> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) => items.get(index).copied(),
                Object::Tuple(items) => items.get(index).copied(),
                Object::Cons { .. } => {
                    let mut current = value;
                    for _ in 0..index {
                        match current {
                            Value::Ref(id) => match self.heap.get(id) {
                                Object::Cons { cdr, .. } => current = *cdr,
                                _ => return None,
                            },
                            _ => return None,
                        }
                    }
                    match current {
                        Value::Ref(id) => match self.heap.get(id) {
                            Object::Cons { car, .. } => Some(*car),
                            _ => None,
                        },
                        _ => None,
                    }
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// A proper list of the elements of a sequential value from `index`.
    fn sequence_rest(&mut self, value: Value, index: usize) -> Value {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Vector(items) => {
                    let tail: Vec<Value> = items.iter().skip(index).copied().collect();
                    let mut result = Value::NIL;
                    for item in tail.into_iter().rev() {
                        result = Value::object(self.heap.alloc(Object::Cons {
                            car: item,
                            cdr: result,
                        }));
                    }
                    result
                }
                Object::Tuple(items) => {
                    let tail: Vec<Value> = items.iter().skip(index).copied().collect();
                    let mut result = Value::NIL;
                    for item in tail.into_iter().rev() {
                        result = Value::object(self.heap.alloc(Object::Cons {
                            car: item,
                            cdr: result,
                        }));
                    }
                    result
                }
                Object::Cons { .. } => {
                    let mut current = value;
                    for _ in 0..index {
                        match current {
                            Value::Ref(id) => match self.heap.get(id) {
                                Object::Cons { cdr, .. } => current = *cdr,
                                _ => return Value::NIL,
                            },
                            _ => return Value::NIL,
                        }
                    }
                    current
                }
                _ => Value::NIL,
            },
            _ => Value::NIL,
        }
    }

    /// Number of live heap objects.
    pub fn live_objects(&self) -> usize {
        self.heap.len()
    }

    /// Number of heap slots (including free slots).
    pub fn heap_capacity(&self) -> usize {
        self.heap.capacity()
    }

    /// Total number of heap allocations since the VM was created.
    pub fn allocation_count(&self) -> usize {
        self.heap.allocations()
    }

    /// The greatest number of simultaneously live frames seen during the most
    /// recent evaluation. Used to verify tail-call frame reuse.
    pub fn peak_frames(&self) -> usize {
        self.peak_frames
    }

    /// The current value-stack depth. Used to verify that unwinding restores
    /// the stack (P12).
    pub fn stack_depth(&self) -> usize {
        self.stack.len()
    }

    // ------------------------------------------------------------------
    // Roots and collection
    // ------------------------------------------------------------------

    /// Register a value as a GC root.
    pub fn push_root(&mut self, value: Value) {
        self.roots.push(value);
    }

    /// Remove and return the most recent root, if any.
    pub fn pop_root(&mut self) -> Option<Value> {
        self.roots.pop()
    }

    /// Number of values currently on the native root stack.
    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    /// Run a collection. This is the hook behind the core `(gc)` operation.
    pub fn gc(&mut self) -> GcStats {
        let mut roots = Vec::new();
        roots.extend_from_slice(&self.roots);
        roots.extend_from_slice(&self.stack);
        for &namespace in self.namespaces.values() {
            roots.push(Value::object(namespace));
        }
        for frame in &self.frames {
            for upvalue in &frame.upvalues {
                if let UpvalueState::Closed(value) = upvalue.borrow().state {
                    roots.push(value);
                }
            }
            frame.proto.collect_constants(&mut roots);
        }
        roots.extend(self.defaults.values().copied());
        roots.extend(self.method_cache.values().copied());
        for methods in self.extensions.values() {
            roots.extend(methods.iter().map(|(_, value)| *value));
        }
        roots.extend(self.types.values().map(|&id| Value::object(id)));
        gc::collect(&mut self.heap, &roots)
    }

    // ------------------------------------------------------------------
    // Diagnostics
    // ------------------------------------------------------------------

    /// The diagnostic type name of a value.
    pub fn type_name(&self, value: Value) -> &'static str {
        match value {
            Value::Nil => "Nil",
            Value::Bool(_) => "Boolean",
            Value::Int(_) => "Int",
            Value::UInt(_) => "UInt",
            Value::Float(_) => "Float",
            Value::Char(_) => "Char",
            Value::Ref(id) => self.heap.get(id).kind(),
        }
    }

    /// A diagnostic representation of a value.
    pub fn repr(&self, value: Value) -> String {
        self.repr_inner(value, 0)
    }

    fn repr_inner(&self, value: Value, depth: usize) -> String {
        if depth > 32 {
            return "...".to_string();
        }
        match value {
            Value::Nil => "nil".to_string(),
            Value::Bool(true) => "true".to_string(),
            Value::Bool(false) => "false".to_string(),
            Value::Int(i) => i.to_string(),
            Value::UInt(u) => format!("{u}u"),
            Value::Float(f) => format_float(f),
            Value::Char(c) => format_char(c),
            Value::Ref(id) => match self.heap.get(id) {
                Object::String(s) => format_string(s),
                Object::Symbol { namespace, name } => match namespace {
                    Some(namespace) => format!("{}/{}", namespace, name),
                    None => name.to_string(),
                },
                Object::Keyword { namespace, name } => match namespace {
                    Some(namespace) => format!(":{}/{}", namespace, name),
                    None => format!(":{name}"),
                },
                Object::Cons { .. } => self.repr_list(id, depth),
                Object::Vector(items) => {
                    let mut out = String::from("@[");
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        out.push_str(&self.repr_inner(*item, depth + 1));
                    }
                    out.push(']');
                    out
                }
                Object::Tuple(items) => {
                    let mut out = String::from("[");
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        out.push_str(&self.repr_inner(*item, depth + 1));
                    }
                    out.push(']');
                    out
                }
                Object::Map(map) => {
                    let mut out = String::from("@{");
                    for (i, (key, val)) in map.iter_live().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        out.push_str(&self.repr_inner(*key, depth + 1));
                        out.push(' ');
                        out.push_str(&self.repr_inner(*val, depth + 1));
                    }
                    out.push('}');
                    out
                }
                Object::Struct(map) => {
                    let mut out = String::from("{");
                    for (i, (key, val)) in map.iter_live().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        out.push_str(&self.repr_inner(*key, depth + 1));
                        out.push(' ');
                        out.push_str(&self.repr_inner(*val, depth + 1));
                    }
                    out.push('}');
                    out
                }
                Object::VectorSlice { base, start, end } => {
                    let mut out = String::from("@[");
                    if let Object::Vector(items) = self.heap.get(*base) {
                        for (i, item) in items[*start..*end].iter().enumerate() {
                            if i > 0 {
                                out.push(' ');
                            }
                            out.push_str(&self.repr_inner(*item, depth + 1));
                        }
                    }
                    out.push(']');
                    out
                }
                Object::StringSlice { base, start, end } => match self.heap.get(*base) {
                    Object::String(text) => {
                        let sub: String = text.chars().skip(*start).take(*end - *start).collect();
                        format_string(&sub)
                    }
                    _ => "#<StringSlice>".to_string(),
                },
                Object::Reference { .. } => "#<Reference>".to_string(),
                Object::Iterator { .. } => "#<Iterator>".to_string(),
                Object::Record { descriptor, fields } => {
                    let (name, field_names) = match self.heap.get(*descriptor) {
                        Object::Type { name, fields, .. } => (name.to_string(), fields.clone()),
                        _ => ("?".to_string(), Vec::new()),
                    };
                    let mut out = format!("#<{name}");
                    for (index, value) in fields.iter().enumerate() {
                        out.push(' ');
                        if let Some(field) = field_names.get(index) {
                            out.push(':');
                            out.push_str(field);
                            out.push(' ');
                        }
                        out.push_str(&self.repr_inner(*value, depth + 1));
                    }
                    out.push('>');
                    out
                }
                Object::Type { name, .. } => format!("#<Type {name}>"),
                Object::Protocol { name, .. } => format!("#<Protocol {name}>"),
                Object::Method { protocol, name } => match self.heap.get(*protocol) {
                    Object::Protocol {
                        name: protocol_name,
                        ..
                    } => {
                        format!("#<Method {protocol_name}/{name}>")
                    }
                    _ => format!("#<Method {name}>"),
                },
                Object::Var(var) => format!("#<Var {}/{}>", var.namespace, var.name),
                Object::Exception { payload } => self.repr_inner(*payload, depth + 1),
                Object::Namespace(namespace) => {
                    format!("#<Namespace {}>", namespace.name)
                }
                other => format!("#<{}>", other.kind()),
            },
        }
    }

    fn repr_list(&self, id: ObjId, depth: usize) -> String {
        let mut out = String::from("(");
        let mut current = id;
        let mut first = true;
        let mut steps = 0usize;
        loop {
            steps += 1;
            if steps > 10_000 {
                out.push_str(" ...");
                break;
            }
            match self.heap.get(current) {
                Object::Cons { car, cdr } => {
                    if !first {
                        out.push(' ');
                    }
                    first = false;
                    out.push_str(&self.repr_inner(*car, depth + 1));
                    match cdr {
                        Value::Ref(next) => current = *next,
                        Value::Nil => break,
                        other => {
                            out.push_str(" . ");
                            out.push_str(&self.repr_inner(*other, depth + 1));
                            break;
                        }
                    }
                }
                _ => {
                    out.push_str(" . ");
                    out.push_str(&self.repr_inner(Value::object(current), depth + 1));
                    break;
                }
            }
        }
        out.push(')');
        out
    }

    // ------------------------------------------------------------------
    // Reading
    // ------------------------------------------------------------------

    /// Read exactly one form from `source`, rejecting trailing input.
    pub fn read_string(&mut self, source: &str) -> Result<Value> {
        self.read_string_with(source, &ReadContext::default())
    }

    /// Read exactly one form using an explicit namespace context (for `::`).
    pub fn read_string_with(&mut self, source: &str, context: &ReadContext) -> Result<Value> {
        Reader::new(self, source, context.clone()).read_exactly_one()
    }

    /// Read every form in `source` until end of input.
    pub fn read_all(&mut self, source: &str) -> Result<Vec<Value>> {
        Reader::new(self, source, ReadContext::default()).read_all()
    }

    /// Read the complete forms at the start of `source` (P13 REPL support),
    /// returning them and the byte offset of the unread remainder.
    pub fn read_prefix(&mut self, source: &str) -> Result<(Vec<Value>, usize)> {
        Reader::new(self, source, ReadContext::default()).read_prefix()
    }

    /// Read exactly one form, rejecting trailing input (the `read-string`
    /// native).
    pub fn read_one_form(&mut self, source: &str) -> Result<Value> {
        let mut reader = Reader::new(self, source, ReadContext::default());
        let form = reader
            .read_one()?
            .ok_or_else(|| Error::exception("read", "no form to read"))?;
        if reader.read_one()?.is_some() {
            return Err(Error::exception("read", "unexpected trailing input"));
        }
        Ok(form)
    }

    // ------------------------------------------------------------------
    // Compilation and evaluation
    // ------------------------------------------------------------------

    /// Read, compile, and execute `source`, returning the last form's value.
    ///
    /// Evaluation advances by top-level form, so a runtime `in-ns`/`alias`/
    /// `refer` (or compile-time `ns`/`defmacro`) affects the forms that follow
    /// (P13, matching the C read-eval-print loop).
    pub fn eval_str(&mut self, source: &str) -> Result<Value> {
        let forms = self.read_all(source)?;
        self.eval_forms(&forms)
    }

    /// Compile and execute each form in order, returning the last value.
    ///
    /// The forms and the running result are pushed as native roots so that a
    /// `(gc)` performed by one form cannot collect the forms still to come
    /// (D2: Rust-held values must be registered explicitly).
    pub fn eval_forms(&mut self, forms: &[Value]) -> Result<Value> {
        let base = self.roots.len();
        self.roots.extend_from_slice(forms);
        self.roots.push(Value::NIL);
        let last_slot = self.roots.len() - 1;

        let mut last = Value::NIL;
        let mut outcome: Result<()> = Ok(());
        for form in forms {
            match crate::compiler::compile_program(self, &[*form]) {
                Ok(proto) => match self.execute(proto) {
                    Ok(value) => {
                        last = value;
                        self.roots[last_slot] = value;
                    }
                    Err(err) => {
                        outcome = Err(err);
                        break;
                    }
                },
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            }
        }

        self.roots.truncate(base);
        outcome?;
        Ok(last)
    }

    /// Compile and execute a single form in `namespace` (the `eval` native).
    pub fn eval_form(&mut self, form: Value, namespace: ObjId) -> Result<Value> {
        let saved = self.current_namespace;
        self.current_namespace = namespace;
        let result = match crate::compiler::compile_program(self, &[form]) {
            Ok(proto) => self.execute(proto),
            Err(err) => Err(err),
        };
        self.current_namespace = saved;
        result
    }

    /// The payload of an `Exception`, or `value` unchanged.
    pub fn unwrap_exception(&self, value: Value) -> Value {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Exception { payload } => *payload,
                _ => value,
            },
            _ => value,
        }
    }

    /// Resolve a namespace object from a namespace, symbol, or keyword value.
    pub fn namespace_from_value(&self, value: Value) -> Result<ObjId> {
        let Value::Ref(id) = value else {
            return Err(Error::exception("eval", "expected a namespace"));
        };
        match self.heap.get(id) {
            Object::Namespace(_) => Ok(id),
            Object::Symbol { name, .. } | Object::Keyword { name, .. } => self
                .find_namespace(name)
                .ok_or_else(|| Error::exception("eval", format!("unknown namespace: {name}"))),
            _ => Err(Error::exception("eval", "expected a namespace")),
        }
    }

    /// Read and compile `source`, returning a disassembly.
    pub fn disassemble_str(&mut self, source: &str) -> Result<String> {
        let forms = self.read_all(source)?;
        let proto = crate::compiler::compile_program(self, &forms)?;
        Ok(bytecode::disassemble(&proto))
    }

    fn execute(&mut self, entry: Rc<FunctionProto>) -> Result<Value> {
        let entry_base = self.stack.len();
        let saved_frames = self.frames.len();
        let result = self.run(entry, entry_base, Vec::new());
        self.frames.truncate(saved_frames);
        self.stack.truncate(entry_base);
        result
    }

    /// Call a function or native value with evaluated arguments (P7).
    ///
    /// Used by the compiler to invoke macros at expansion time and by
    /// `macroexpand-1`/`macroexpand`. A bytecode callee runs in a fresh entry
    /// frame, so this is not reentrant with an active `run`.
    pub fn call_value(&mut self, callee: Value, args: &[Value]) -> Result<Value> {
        if let Some(native) = self.native_function(callee) {
            return native(self, args);
        }
        let Value::Ref(id) = callee else {
            return Err(Error::exception(
                "type",
                format!("cannot call a {}", self.type_name(callee)),
            ));
        };
        let (proto, upvalues) = match self.heap.get(id) {
            Object::Function { proto, upvalues } => (Rc::clone(proto), upvalues.clone()),
            _ => {
                return Err(Error::exception(
                    "type",
                    format!("cannot call a {}", self.type_name(callee)),
                ))
            }
        };
        if !arity_ok(&proto, args.len()) {
            return Err(arity_error_for(&proto, args.len()));
        }
        let entry_base = self.stack.len();
        let saved_frames = self.frames.len();
        self.stack.extend_from_slice(args);
        let needed = entry_base + proto.max_registers as usize;
        if self.stack.len() < needed {
            self.stack.resize(needed, Value::NIL);
        }
        self.pack_call_args(entry_base, args.len(), proto.pack_args());
        let result = self.run(proto, entry_base, upvalues);
        self.frames.truncate(saved_frames);
        self.stack.truncate(entry_base);
        result
    }

    fn run(
        &mut self,
        entry: Rc<FunctionProto>,
        entry_base: usize,
        entry_upvalues: Vec<UpvalueRef>,
    ) -> Result<Value> {
        let needed = entry_base + entry.max_registers as usize;
        if self.stack.len() < needed {
            self.stack.resize(needed, Value::NIL);
        }
        self.frames.push(Frame {
            proto: entry,
            base: entry_base,
            upvalues: entry_upvalues,
            caller_pc: 0,
            caller_base: 0,
            ret_reg: 0,
            top: true,
            pc: 0,
        });
        self.note_frame();
        let floor = self.frames.len() - 1;

        loop {
            let index = self.frames.len() - 1;
            let proto = self.frames[index].proto.clone();
            let base = self.frames[index].base;
            let pc = self.frames[index].pc;
            let upvalues = self.frames[index].upvalues.clone();
            match self.run_frame(proto, base, pc, upvalues) {
                Ok(value) => return Ok(value),
                Err(err) => {
                    if !self.dispatch_exception(&err, floor)? {
                        return Err(err);
                    }
                }
            }
        }
    }

    /// Run instructions until the entry frame returns (or an error escapes).
    ///
    /// The frame's `pc` is kept current so the exception dispatcher can find the
    /// handler covering the raising instruction (P12).
    fn run_frame(
        &mut self,
        mut proto: Rc<FunctionProto>,
        mut base: usize,
        mut pc: usize,
        mut upvalues: Vec<UpvalueRef>,
    ) -> Result<Value> {
        loop {
            if let Some(frame) = self.frames.last_mut() {
                frame.pc = pc;
            }
            let instruction = proto.code[pc];
            pc += 1;
            let op = bytecode::op_of(instruction);
            let a = bytecode::a_of(instruction) as usize;
            let b = bytecode::b_of(instruction) as usize;
            let c = bytecode::c_of(instruction) as usize;

            match op {
                OpCode::Nop => {}
                OpCode::Move => self.stack[base + a] = self.stack[base + b],
                OpCode::LoadK => {
                    let index = bytecode::bc16(instruction) as usize;
                    self.stack[base + a] = proto.constants[index];
                }
                OpCode::LoadI => {
                    self.stack[base + a] = Value::int(bytecode::sbx16(instruction) as i64);
                }
                OpCode::LoadNil => self.stack[base + a] = Value::NIL,
                OpCode::LoadBool => self.stack[base + a] = Value::bool(b != 0),
                OpCode::NewVector => {
                    let items: Vec<Value> = (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                    let id = self.heap.alloc(Object::Vector(items));
                    self.stack[base + a] = Value::object(id);
                }
                OpCode::NewTuple => {
                    let items: Vec<Value> = (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                    let id = self.heap.alloc(Object::Tuple(items));
                    self.stack[base + a] = Value::object(id);
                }
                OpCode::NewMap => {
                    let mut map = Map::empty();
                    for i in 0..b {
                        let key = self.stack[base + a + 1 + 2 * i];
                        let value = self.stack[base + a + 2 + 2 * i];
                        self.map_insert(&mut map, key, value)?;
                    }
                    let id = self.heap.alloc(Object::Map(map));
                    self.stack[base + a] = Value::object(id);
                }
                OpCode::NewStruct => {
                    let mut map = Map::empty();
                    for i in 0..b {
                        let key = self.stack[base + a + 1 + 2 * i];
                        let value = self.stack[base + a + 2 + 2 * i];
                        self.map_insert(&mut map, key, value)?;
                    }
                    let id = self.heap.alloc(Object::Struct(map));
                    self.stack[base + a] = Value::object(id);
                }
                OpCode::Add | OpCode::Sub | OpCode::Mul | OpCode::Div | OpCode::Mod => {
                    let lhs = self.stack[base + b];
                    let rhs = self.stack[base + c];
                    let value = self.binary(op, lhs, rhs)?;
                    self.stack[base + a] = value;
                }
                OpCode::Neg => {
                    let value = self.neg(self.stack[base + b])?;
                    self.stack[base + a] = value;
                }
                OpCode::Not => {
                    self.stack[base + a] = Value::bool(!truthy(self.stack[base + b]));
                }
                OpCode::Eq => {
                    let lhs = self.stack[base + b];
                    let rhs = self.stack[base + c];
                    let value = self.equal_value(lhs, rhs)?;
                    self.stack[base + a] = Value::bool(value);
                }
                OpCode::Lt | OpCode::Le | OpCode::Gt | OpCode::Ge => {
                    let lhs = self.stack[base + b];
                    let rhs = self.stack[base + c];
                    self.stack[base + a] = Value::bool(self.compare(op, lhs, rhs)?);
                }
                OpCode::Jmp => {
                    pc = (pc as isize + bytecode::sbx16(instruction) as isize) as usize;
                }
                OpCode::JmpIf => {
                    if truthy(self.stack[base + a]) {
                        pc = (pc as isize + bytecode::sbx16(instruction) as isize) as usize;
                    }
                }
                OpCode::JmpIfNot => {
                    if !truthy(self.stack[base + a]) {
                        pc = (pc as isize + bytecode::sbx16(instruction) as isize) as usize;
                    }
                }
                OpCode::Call => {
                    let callee = self.stack[base + a];
                    if let Some(native) = self.native_function(callee) {
                        let args: Vec<Value> =
                            (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                        let result = native(self, &args)?;
                        self.stack[base + a] = result;
                    } else if self.is_invokable(callee) {
                        let args: Vec<Value> =
                            (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                        let result = self.invoke_value(callee, &args)?;
                        self.stack[base + a] = result;
                    } else {
                        let (callee_proto, callee_upvalues) = self.closure_parts(callee)?;
                        if !arity_ok(&callee_proto, b) {
                            return Err(arity_error_for(&callee_proto, b));
                        }
                        let callee_base = base + a + 1;
                        self.frames.push(Frame {
                            proto: callee_proto.clone(),
                            base: callee_base,
                            upvalues: std::mem::take(&mut upvalues),
                            caller_pc: pc,
                            caller_base: base,
                            ret_reg: a as u8,
                            top: false,
                            pc: 0,
                        });
                        self.note_frame();
                        proto = callee_proto;
                        base = callee_base;
                        pc = 0;
                        upvalues = callee_upvalues;
                        let needed = base + proto.max_registers as usize;
                        if self.stack.len() < needed {
                            self.stack.resize(needed, Value::NIL);
                        }
                        self.pack_call_args(callee_base, b, proto.pack_args());
                    }
                }
                OpCode::TailCall => {
                    let callee = self.stack[base + a];
                    if let Some(native) = self.native_function(callee) {
                        let args: Vec<Value> =
                            (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                        let result = native(self, &args)?;
                        self.stack[base + a] = result;
                        match self.return_from_frame(base, a, 1) {
                            ReturnOutcome::Done(value) => break Ok(value),
                            ReturnOutcome::Caller {
                                proto: next_proto,
                                base: next_base,
                                pc: next_pc,
                                upvalues: next_upvalues,
                            } => {
                                proto = next_proto;
                                base = next_base;
                                pc = next_pc;
                                upvalues = next_upvalues;
                            }
                        }
                    } else if self.is_invokable(callee) {
                        let args: Vec<Value> =
                            (0..b).map(|i| self.stack[base + a + 1 + i]).collect();
                        let result = self.invoke_value(callee, &args)?;
                        self.stack[base + a] = result;
                        match self.return_from_frame(base, a, 1) {
                            ReturnOutcome::Done(value) => break Ok(value),
                            ReturnOutcome::Caller {
                                proto: next_proto,
                                base: next_base,
                                pc: next_pc,
                                upvalues: next_upvalues,
                            } => {
                                proto = next_proto;
                                base = next_base;
                                pc = next_pc;
                                upvalues = next_upvalues;
                            }
                        }
                    } else {
                        let (callee_proto, callee_upvalues) = self.closure_parts(callee)?;
                        if !arity_ok(&callee_proto, b) {
                            return Err(arity_error_for(&callee_proto, b));
                        }
                        self.close_upvalues(base);
                        let source = base + a + 1;
                        self.stack.copy_within(source..source + b, base);
                        proto = callee_proto;
                        upvalues = callee_upvalues;
                        pc = 0;
                        let frame = self.frames.last_mut().expect("current frame");
                        frame.proto = proto.clone();
                        frame.upvalues = upvalues.clone();
                        let needed = base + proto.max_registers as usize;
                        if self.stack.len() < needed {
                            self.stack.resize(needed, Value::NIL);
                        }
                        self.pack_call_args(base, b, proto.pack_args());
                    }
                }
                OpCode::Return => match self.return_from_frame(base, a, b) {
                    ReturnOutcome::Done(value) => break Ok(value),
                    ReturnOutcome::Caller {
                        proto: next_proto,
                        base: next_base,
                        pc: next_pc,
                        upvalues: next_upvalues,
                    } => {
                        proto = next_proto;
                        base = next_base;
                        pc = next_pc;
                        upvalues = next_upvalues;
                    }
                },
                OpCode::Closure => {
                    let nested = proto.protos[b].clone();
                    let mut captured = Vec::with_capacity(nested.upvalue_specs.len());
                    for spec in &nested.upvalue_specs {
                        let upvalue = match spec {
                            UpvalueSpec::ParentLocal(register) => {
                                self.find_or_create_upvalue(base + *register as usize)
                            }
                            UpvalueSpec::ParentUpvalue(index) => {
                                Rc::clone(&upvalues[*index as usize])
                            }
                        };
                        captured.push(upvalue);
                    }
                    let value = self.alloc_function(nested, captured);
                    self.stack[base + a] = value;
                }
                OpCode::GetUpval => {
                    let state = upvalues[b].borrow().state;
                    let value = match state {
                        UpvalueState::Open(index) => self.stack[index],
                        UpvalueState::Closed(value) => value,
                    };
                    self.stack[base + a] = value;
                }
                OpCode::SetUpval => {
                    let value = self.stack[base + a];
                    let state = upvalues[b].borrow().state;
                    match state {
                        UpvalueState::Open(index) => self.stack[index] = value,
                        UpvalueState::Closed(_) => {
                            *upvalues[b].borrow_mut() = Upvalue::closed(value);
                        }
                    }
                }
                OpCode::GetVar => {
                    let index = bytecode::bc16(instruction) as usize;
                    let value = match proto.constants[index] {
                        Value::Ref(id) => self.var_value(id),
                        _ => Value::NIL,
                    };
                    self.stack[base + a] = value;
                }
                OpCode::SetVar => {
                    let index = bytecode::bc16(instruction) as usize;
                    let value = self.stack[base + a];
                    if let Value::Ref(id) = proto.constants[index] {
                        self.set_var_value(id, value);
                    }
                }
                OpCode::Close => self.close_upvalues(base + a),
                OpCode::BindFail => {
                    return Err(Error::exception("bind", "pattern match failed"));
                }
                OpCode::Len => {
                    let value = self.stack[base + b];
                    let length = self.sequence_len(value).map_or(-1, |n| n as i64);
                    self.stack[base + a] = Value::int(length);
                }
                OpCode::Elem => {
                    let value = self.stack[base + b];
                    let index = self.stack[base + c];
                    let element = match index {
                        Value::Int(i) if i >= 0 => self.sequence_elem(value, i as usize),
                        _ => None,
                    };
                    self.stack[base + a] = element.unwrap_or(Value::NIL);
                }
                OpCode::Rest => {
                    let value = self.stack[base + b];
                    let index = self.stack[base + c];
                    let rest = match index {
                        Value::Int(i) if i >= 0 => self.sequence_rest(value, i as usize),
                        _ => Value::NIL,
                    };
                    self.stack[base + a] = rest;
                }
                OpCode::Isa => {
                    let value = self.stack[base + b];
                    let type_value = self.stack[base + c];
                    self.stack[base + a] = Value::bool(self.isa(value, type_value));
                }
                OpCode::Cons => {
                    let car = self.stack[base + b];
                    let cdr = self.stack[base + c];
                    self.stack[base + a] = self.alloc_cons(car, cdr);
                }
                OpCode::Append => {
                    let sequence = self.stack[base + b];
                    let tail = self.stack[base + c];
                    let items = self.iterable_items(sequence).ok_or_else(|| {
                        Error::exception(
                            "type",
                            format!("cannot append a {}", self.type_name(sequence)),
                        )
                    })?;
                    let mut result = tail;
                    for item in items.into_iter().rev() {
                        result = self.alloc_cons(item, result);
                    }
                    self.stack[base + a] = result;
                }
                OpCode::ToVector => {
                    let value = self.stack[base + b];
                    let items = self.iterable_items(value).ok_or_else(|| {
                        Error::exception(
                            "type",
                            format!("cannot convert a {} to a vector", self.type_name(value)),
                        )
                    })?;
                    let id = self.heap.alloc(Object::Vector(items));
                    self.stack[base + a] = Value::object(id);
                }
                OpCode::ToTuple => {
                    let value = self.stack[base + b];
                    let items = self.iterable_items(value).ok_or_else(|| {
                        Error::exception(
                            "type",
                            format!("cannot convert a {} to a tuple", self.type_name(value)),
                        )
                    })?;
                    let id = self.heap.alloc(Object::Tuple(items));
                    self.stack[base + a] = Value::object(id);
                }
            }
        }
    }

    fn note_frame(&mut self) {
        self.peak_frames = self.peak_frames.max(self.frames.len());
    }

    /// Deliver an exception to the innermost handler at or above `floor`.
    ///
    /// Returns `true` when a handler was found (the frame is repositioned and
    /// the payload deposited); `false` when the exception escaped every frame
    /// down to `floor` (all of which have been popped).
    fn dispatch_exception(&mut self, err: &Error, floor: usize) -> Result<bool> {
        let payload = self.exception_payload(err);
        while self.frames.len() > floor {
            let index = self.frames.len() - 1;
            let pc = self.frames[index].pc as u32;
            let base = self.frames[index].base;
            let handler = self.frames[index].proto.find_handler(pc).copied();
            if let Some(handler) = handler {
                self.stack[base + handler.register as usize] = payload;
                self.frames[index].pc = handler.target as usize;
                return Ok(true);
            }
            self.close_upvalues(base);
            self.frames.pop();
        }
        Ok(false)
    }

    /// The payload value for an in-flight error (D3 convention: a cons of a
    /// kind symbol and a detail value).
    fn exception_payload(&mut self, err: &Error) -> Value {
        let (kind, message) = match err {
            Error::Thrown(payload) => return *payload,
            Error::Exception { kind, message } => (*kind, message.clone()),
            Error::Message(message) => ("error", message.clone()),
            Error::Io(message) => ("io", message.clone()),
            Error::NotImplemented(what) => ("error", format!("not implemented: {what}")),
            Error::Incomplete => ("read", "incomplete input".to_string()),
        };
        let kind = self.alloc_symbol(kind);
        let message = self.alloc_string(message);
        self.alloc_cons(kind, message)
    }

    /// The native function behind a value, if it is one.
    fn native_function(&self, value: Value) -> Option<NativeFn> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Native { function, .. } => Some(*function),
                _ => None,
            },
            _ => None,
        }
    }

    /// Pack a call's arguments into a list at `R[0]` for a function that binds
    /// its parameter vector as a pattern (`&opt`/`&`).
    fn pack_call_args(&mut self, frame_base: usize, count: usize, pack: bool) {
        if !pack {
            return;
        }
        let items: Vec<Value> = (0..count).map(|i| self.stack[frame_base + i]).collect();
        let list = build_list(self, &items);
        self.stack[frame_base] = list;
    }

    /// Pop the current frame and move its results to the caller (or finish).
    fn return_from_frame(&mut self, base: usize, a: usize, b: usize) -> ReturnOutcome {
        let results: Vec<Value> = (0..b).map(|i| self.stack[base + a + i]).collect();
        let frame = self.frames.pop().expect("current frame");
        self.close_upvalues(frame.base);
        if frame.top {
            self.stack.truncate(frame.base);
            return ReturnOutcome::Done(results.first().copied().unwrap_or(Value::NIL));
        }
        let caller_proto = self.frames.last().expect("caller frame").proto.clone();
        let caller_base = frame.caller_base;
        let dst = caller_base + frame.ret_reg as usize;
        for (i, value) in results.iter().enumerate() {
            self.stack[dst + i] = *value;
        }
        let caller_end = caller_base + caller_proto.max_registers as usize;
        self.stack.truncate(caller_end.max(dst + b));
        ReturnOutcome::Caller {
            proto: caller_proto,
            base: caller_base,
            pc: frame.caller_pc,
            upvalues: frame.upvalues,
        }
    }

    fn closure_parts(&self, value: Value) -> Result<(Rc<FunctionProto>, Vec<UpvalueRef>)> {
        match value {
            Value::Ref(id) => match self.heap.get(id) {
                Object::Function { proto, upvalues } => Ok((proto.clone(), upvalues.clone())),
                other => Err(Error::exception(
                    "invoke",
                    format!("cannot call a {}", other.kind()),
                )),
            },
            _ => Err(Error::exception(
                "invoke",
                format!("cannot call a {}", self.type_name(value)),
            )),
        }
    }

    fn binary(&mut self, op: OpCode, lhs: Value, rhs: Value) -> Result<Value> {
        if let Some(method) = arithmetic_method(op) {
            if let Some(value) = self.try_extension("Arithmetic", method, lhs, &[rhs])? {
                return Ok(value);
            }
        }
        match (lhs, rhs) {
            (Value::Int(x), Value::Int(y)) => int_binary(op, x, y),
            (Value::UInt(x), Value::UInt(y)) => uint_binary(op, x, y),
            (Value::Float(x), Value::Float(y)) => float_binary(op, x, y),
            (Value::Int(x), Value::Float(y)) => float_binary(op, x as f64, y),
            (Value::Float(x), Value::Int(y)) => float_binary(op, x, y as f64),
            (Value::UInt(x), Value::Float(y)) => float_binary(op, x as f64, y),
            (Value::Float(x), Value::UInt(y)) => float_binary(op, x, y as f64),
            (Value::Int(_), Value::UInt(_)) | (Value::UInt(_), Value::Int(_)) => {
                Err(Error::exception(
                    "cast",
                    "mixed Int/UInt arithmetic requires an explicit conversion",
                ))
            }
            _ => {
                let method = arithmetic_method(op).unwrap_or(op.name());
                Err(Error::exception(
                    "protocol",
                    format!(
                        "no implementation for {method} on a {} and a {}",
                        self.type_name(lhs),
                        self.type_name(rhs)
                    ),
                ))
            }
        }
    }

    fn neg(&mut self, value: Value) -> Result<Value> {
        if let Some(result) = self.try_extension("Arithmetic", "neg", value, &[])? {
            return Ok(result);
        }
        match value {
            Value::Int(x) => Ok(Value::int(x.wrapping_neg())),
            Value::UInt(x) => Ok(Value::uint(x.wrapping_neg())),
            Value::Float(x) => Ok(Value::float(-x)),
            _ => Err(Error::exception(
                "protocol",
                format!("cannot negate a {}", self.type_name(value)),
            )),
        }
    }

    fn compare(&mut self, op: OpCode, lhs: Value, rhs: Value) -> Result<bool> {
        if let Some(value) = self.try_extension("Comparable", "cmp", lhs, &[rhs])? {
            let ordering = match value {
                Value::Int(i) => i.cmp(&0),
                _ => {
                    return Err(Error::exception(
                        "protocol",
                        "Comparable/cmp must return an Int",
                    ))
                }
            };
            return Ok(ordering_matches(op, ordering));
        }
        if let (Some(lhs), Some(rhs)) = (self.string_value(lhs), self.string_value(rhs)) {
            return Ok(ordering_matches(op, lhs.chars().cmp(rhs.chars())));
        }
        if let Some(ordering) = numeric_cmp(lhs, rhs) {
            return Ok(ordering_matches(op, ordering));
        }
        Err(Error::exception(
            "protocol",
            format!(
                "cannot compare a {} and a {}",
                self.type_name(lhs),
                self.type_name(rhs)
            ),
        ))
    }

    /// Structural equality, then the `Equatable` protocol (P9).
    fn equal_value(&mut self, a: Value, b: Value) -> Result<bool> {
        if let Some(value) = self.try_extension("Equatable", "equal", a, &[b])? {
            return Ok(truthy(value));
        }
        self.equal(a, b)
    }

    /// Compare two nested values on the `=` path: try the left operand's
    /// `Equatable` implementation, then fall back to structural equality while
    /// preserving the caller's cycle-detection set.
    fn equal_element(
        &mut self,
        a: Value,
        b: Value,
        seen: &mut Vec<(ObjId, ObjId)>,
    ) -> Result<bool> {
        if let Some(value) = self.try_extension("Equatable", "equal", a, &[b])? {
            return Ok(truthy(value));
        }
        self.equal_inner(a, b, seen)
    }
}

/// Maximum number of steps `macroexpand` performs before giving up.
const MAX_MACRO_EXPANSIONS: usize = 1000;

/// FNV-1a offset basis, used for deterministic map-key hashing.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Fold `bytes` into a running FNV-1a hash.
fn fnv_mix(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Start a hash seeded with a type tag, keeping distinct types in distinct
/// domains.
fn hash_tag(tag: u64) -> u64 {
    fnv_mix(FNV_OFFSET, &tag.to_le_bytes())
}

/// Fold a `u64` into a running hash.
fn hash_mix(hash: u64, value: u64) -> u64 {
    fnv_mix(hash, &value.to_le_bytes())
}

/// Fold a byte string into a running hash.
fn hash_bytes(hash: u64, bytes: &[u8]) -> u64 {
    fnv_mix(hash, bytes)
}

/// A fallback identity hash for raw storage of keys that cannot be hashed.
/// Validated runtime maps never take this path.
fn identity_hash(value: Value) -> u64 {
    match value {
        Value::Ref(id) => hash_mix(hash_tag(9), id.index() as u64),
        _ => hash_tag(12),
    }
}

/// Build a proper list from `items`.
pub(crate) fn build_list(vm: &mut Vm, items: &[Value]) -> Value {
    let mut result = Value::NIL;
    for item in items.iter().rev() {
        result = vm.alloc_cons(*item, result);
    }
    result
}

/// Build `(callee args...)`.
pub(crate) fn build_call(vm: &mut Vm, name: &str, args: &[Value]) -> Value {
    let head = vm.alloc_symbol(name);
    let mut items = Vec::with_capacity(args.len() + 1);
    items.push(head);
    items.extend_from_slice(args);
    build_list(vm, &items)
}

/// The text of a symbol or string value.
fn text_of(vm: &Vm, value: Value) -> Option<String> {
    match value {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Symbol { name, .. } => Some(name.to_string()),
            Object::String(text) => Some(text.to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// Resolve the optional namespace argument of the expansion natives.
fn macro_namespace(vm: &Vm, value: Option<&Value>) -> Result<ObjId> {
    match value {
        None | Some(Value::Nil) => Ok(vm.current_namespace),
        Some(Value::Ref(id)) => match vm.heap.get(*id) {
            Object::Namespace(_) => Ok(*id),
            _ => Err(Error::exception(
                "type",
                "namespace argument must be a namespace",
            )),
        },
        _ => Err(Error::exception(
            "type",
            "namespace argument must be a namespace",
        )),
    }
}

fn native_gensym(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() > 1 {
        return Err(arity_error(1, args.len()));
    }
    let prefix = match args.first() {
        None | Some(Value::Nil) => "G".to_string(),
        Some(value) => text_of(vm, *value)
            .ok_or_else(|| Error::exception("type", "gensym prefix must be a symbol or string"))?,
    };
    Ok(vm.fresh_symbol(&prefix))
}

fn native_macroexpand_1(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(arity_error_range(1, 2, args.len()));
    }
    let form = args[0];
    let namespace = macro_namespace(vm, args.get(1))?;
    vm.macroexpand_1(namespace, form)
}

fn native_macroexpand(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(arity_error_range(1, 2, args.len()));
    }
    let form = args[0];
    let namespace = macro_namespace(vm, args.get(1))?;
    vm.macroexpand(namespace, form)
}

fn native_qualify_symbol(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let value = args[0];
    let (symbol_namespace, name) = vm
        .symbol_parts(value)
        .ok_or_else(|| Error::exception("type", "qualify-symbol expects a symbol"))?;
    let symbol_namespace = symbol_namespace.map(str::to_string);
    match vm.resolve_parts(vm.current_namespace, symbol_namespace.as_deref(), name) {
        Some(var) => {
            let namespace = vm.var_namespace(var).to_string();
            let name = vm.var_name(var).to_string();
            Ok(vm.alloc_symbol_parts(Some(&namespace), &name))
        }
        None => Ok(value),
    }
}

fn native_resolve(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let (symbol_namespace, name) = vm
        .symbol_parts(args[0])
        .ok_or_else(|| Error::exception("type", "resolve expects a symbol"))?;
    let symbol_namespace = symbol_namespace.map(str::to_string);
    Ok(
        match vm.resolve_parts(vm.current_namespace, symbol_namespace.as_deref(), name) {
            Some(var) => Value::object(var),
            None => Value::NIL,
        },
    )
}

fn native_with_gensyms(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(arity_error_min(1, args.len()));
    }
    let bindings = args[0];
    let names = match bindings {
        Value::Nil => Vec::new(),
        Value::Ref(id) => vm
            .vector_items(id)
            .ok_or_else(|| Error::exception("syntax", "with-gensyms bindings must be a vector"))?,
        _ => {
            return Err(Error::exception(
                "syntax",
                "with-gensyms bindings must be a vector",
            ))
        }
    };
    let mut pairs = Vec::with_capacity(names.len() * 2);
    for name in &names {
        let text = vm
            .unqualified_symbol_name(*name)
            .map(str::to_string)
            .ok_or_else(|| Error::exception("syntax", "with-gensyms names must be symbols"))?;
        let prefix = vm.alloc_string(text);
        pairs.push(*name);
        pairs.push(build_call(vm, "gensym", &[prefix]));
    }
    let binding_vector = vm.alloc_vector(pairs);
    let mut items = Vec::with_capacity(args.len());
    items.push(binding_vector);
    items.extend_from_slice(&args[1..]);
    Ok(build_call(vm, "let", &items))
}

fn native_defn(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    define_fn_macro(vm, args, false)
}

fn native_defn_private(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    define_fn_macro(vm, args, true)
}

/// `(declare name...)`: create the Vars now so later forms can forward-reference
/// them, without emitting a runtime assignment (which would clobber a macro
/// installed at compile time).
fn native_declare(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    for &arg in args {
        let name = vm
            .unqualified_symbol_name(arg)
            .ok_or_else(|| Error::exception("syntax", "declare names must be unqualified symbols"))?
            .to_string();
        vm.ensure_var(vm.current_namespace, &name);
    }
    Ok(Value::NIL)
}

/// `(def- name value)`: like `def`, but marks the Var private.
fn native_def_private(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    let name_value = args[0];
    let name = vm
        .unqualified_symbol_name(name_value)
        .map(str::to_string)
        .ok_or_else(|| Error::exception("syntax", "def- name must be an unqualified symbol"))?;
    let value = args[1];
    let var = vm.ensure_var(vm.current_namespace, &name);
    vm.set_var_metadata(var, None, true);
    Ok(build_call(vm, "def", &[name_value, value]))
}

fn define_fn_macro(vm: &mut Vm, args: &[Value], private: bool) -> Result<Value> {
    if args.len() < 2 {
        return Err(arity_error_min(2, args.len()));
    }
    let name_value = args[0];
    let name = vm
        .unqualified_symbol_name(name_value)
        .map(str::to_string)
        .ok_or_else(|| Error::exception("syntax", "defn name must be an unqualified symbol"))?;
    let mut rest = &args[1..];
    let mut doc: Option<Box<str>> = None;
    if let Some(Value::Ref(id)) = rest.first() {
        if let Object::String(text) = vm.heap.get(*id) {
            doc = Some(text.clone());
            rest = &rest[1..];
        }
    }
    let var = vm.ensure_var(vm.current_namespace, &name);
    vm.set_var_metadata(var, doc, private);
    let mut fn_items = Vec::with_capacity(rest.len() + 1);
    fn_items.push(vm.alloc_symbol("fn"));
    fn_items.extend_from_slice(rest);
    let function_form = build_list(vm, &fn_items);
    Ok(build_call(vm, "def", &[name_value, function_form]))
}

/// Build `(head args...)`.
fn build_call_with_head(vm: &mut Vm, head: Value, args: &[Value]) -> Value {
    let mut items = Vec::with_capacity(args.len() + 1);
    items.push(head);
    items.extend_from_slice(args);
    build_list(vm, &items)
}

fn native_get(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    if let Some(value) = vm.try_extension("Indexable", "get", args[0], &[args[1]])? {
        return Ok(value);
    }
    vm.collection_get(args[0], args[1])
}

fn native_contains(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    if let Some(value) = vm.try_extension("Indexable", "contains", args[0], &[args[1]])? {
        return Ok(Value::bool(truthy(value)));
    }
    Ok(Value::bool(vm.collection_contains(args[0], args[1])?))
}

/// Whether a value supports `get` (used by map patterns).
fn native_associative_p(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let associative = match args[0] {
        Value::Nil => true,
        Value::Ref(id) => matches!(
            vm.heap.get(id),
            Object::Map(_)
                | Object::Struct(_)
                | Object::Vector(_)
                | Object::Tuple(_)
                | Object::VectorSlice { .. }
                | Object::String(_)
                | Object::StringSlice { .. }
                | Object::Buffer(_)
                | Object::Record { .. }
        ),
        _ => false,
    };
    Ok(Value::bool(associative))
}

/// Presence check for `:keys` patterns: exact for maps, value-based otherwise.
fn native_key_present(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    if let Value::Ref(id) = args[0] {
        if matches!(vm.heap.get(id), Object::Map(_) | Object::Struct(_)) {
            return Ok(Value::bool(vm.map_contains_key(id, args[1])?));
        }
    }
    Ok(Value::bool(matches!(
        vm.collection_get(args[0], args[1]),
        Ok(value) if value != Value::NIL
    )))
}

fn native_put(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 3 {
        return Err(arity_error(3, args.len()));
    }
    if let Some(value) = vm.try_extension("Indexable", "put", args[0], &[args[1], args[2]])? {
        return Ok(value);
    }
    vm.collection_put(args[0], args[1], args[2])
}

fn native_del(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    if let Some(value) = vm.try_extension("Indexable", "del", args[0], &[args[1]])? {
        return Ok(value);
    }
    vm.collection_del(args[0], args[1])
}

fn native_len(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if let Some(value) = vm.try_extension("Sized", "len", args[0], &[])? {
        return Ok(value);
    }
    Ok(Value::int(vm.value_len(args[0])? as i64))
}

fn native_slice(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 2 || args.len() > 3 {
        return Err(arity_error_range(2, 3, args.len()));
    }
    let start = match args[1] {
        Value::Int(i) => i,
        _ => return Err(Error::exception("slice", "slice start must be an Integer")),
    };
    let end = match args.get(2) {
        None => None,
        Some(Value::Int(i)) => Some(*i),
        Some(_) => return Err(Error::exception("slice", "slice end must be an Integer")),
    };
    if let Some(value) = vm.try_extension("Sliceable", "slice", args[0], &args[1..])? {
        return Ok(value);
    }
    vm.collection_slice(args[0], start, end)
}

fn native_copy(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(vm.shallow_copy(args[0]))
}

fn native_deepcopy(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    vm.deep_copy(args[0])
}

fn native_apply(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(arity_error_min(1, args.len()));
    }
    let callee = args[0];
    let mut call_args = Vec::new();
    for arg in &args[1..] {
        match arg {
            Value::Nil => {}
            Value::Ref(id) => match vm.heap.get(*id) {
                Object::Vector(items) | Object::Tuple(items) => {
                    call_args.extend(items.iter().copied())
                }
                Object::Cons { .. } => {
                    let items = vm
                        .list_to_vec(*arg)
                        .ok_or_else(|| Error::exception("apply", "apply expects a proper list"))?;
                    call_args.extend(items);
                }
                _ => call_args.push(*arg),
            },
            _ => call_args.push(*arg),
        }
    }
    vm.call_value(callee, &call_args)
}

fn native_gep(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    vm.collection_gep(args[0], args[1])
}

fn native_set_ref(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    vm.reference_set(args[0], args[1])
}

fn native_deref(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if let Some(value) = vm.try_extension("Iterator", "deref", args[0], &[])? {
        return Ok(value);
    }
    vm.deref_value(args[0])
}

fn native_iter(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if let Some(value) = vm.try_extension("Iterable", "iter", args[0], &[])? {
        return Ok(value);
    }
    vm.make_iterator(args[0])
}

fn native_next(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if let Some(value) = vm.try_extension("Iterator", "next", args[0], &[])? {
        return Ok(value);
    }
    vm.next_iterator(args[0])
}

fn native_hash(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::uint(vm.hash_value(args[0])?))
}

fn native_repr(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if let Some(value) = vm.try_extension("Showable", "repr", args[0], &[])? {
        return Ok(value);
    }
    let text = vm.repr(args[0]);
    Ok(vm.alloc_string(text))
}

fn native_str(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if let [only] = args {
        if let Some(value) = vm.try_extension("Showable", "str", *only, &[])? {
            return Ok(value);
        }
    }
    let mut out = String::new();
    for arg in args {
        out.push_str(&vm.string_form(*arg));
    }
    Ok(vm.alloc_string(out))
}

/// The `(namespace, name)` components a symbol accessor requires.
fn symbol_components<'a>(
    vm: &'a Vm,
    args: &[Value],
    what: &str,
) -> Result<(Option<&'a str>, &'a str)> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    vm.symbol_parts(args[0]).ok_or_else(|| {
        Error::exception(
            "type",
            format!("{what} expects a Symbol, got {}", vm.type_name(args[0])),
        )
    })
}

/// The `(namespace, name)` components a keyword accessor requires.
fn keyword_components<'a>(
    vm: &'a Vm,
    args: &[Value],
    what: &str,
) -> Result<(Option<&'a str>, &'a str)> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    vm.keyword_parts(args[0]).ok_or_else(|| {
        Error::exception(
            "type",
            format!("{what} expects a Keyword, got {}", vm.type_name(args[0])),
        )
    })
}

/// Build the immutable `[namespace name]` tuple shared by the parts accessors.
fn alloc_parts_tuple(vm: &mut Vm, namespace: Option<String>, name: String) -> Value {
    let namespace = match namespace {
        Some(text) => vm.alloc_string(text),
        None => Value::NIL,
    };
    let name = vm.alloc_string(name);
    vm.alloc_tuple(vec![namespace, name])
}

/// `(symbol-name s)`: the local component of a symbol as an ordinary string.
fn native_symbol_name(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (_, name) = symbol_components(vm, args, "symbol-name")?;
    let name = name.to_string();
    Ok(vm.alloc_string(name))
}

/// `(symbol-namespace s)`: the written namespace of a symbol, or `nil`.
fn native_symbol_namespace(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (namespace, _) = symbol_components(vm, args, "symbol-namespace")?;
    let namespace = namespace.map(str::to_string);
    Ok(match namespace {
        Some(text) => vm.alloc_string(text),
        None => Value::NIL,
    })
}

/// `(symbol-parts s)`: an immutable `[namespace name]` tuple.
fn native_symbol_parts(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (namespace, name) = symbol_components(vm, args, "symbol-parts")?;
    let namespace = namespace.map(str::to_string);
    let name = name.to_string();
    Ok(alloc_parts_tuple(vm, namespace, name))
}

/// `(keyword-name k)`: the local component of a keyword as an ordinary string.
fn native_keyword_name(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (_, name) = keyword_components(vm, args, "keyword-name")?;
    let name = name.to_string();
    Ok(vm.alloc_string(name))
}

/// `(keyword-namespace k)`: the written namespace of a keyword, or `nil`.
fn native_keyword_namespace(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (namespace, _) = keyword_components(vm, args, "keyword-namespace")?;
    let namespace = namespace.map(str::to_string);
    Ok(match namespace {
        Some(text) => vm.alloc_string(text),
        None => Value::NIL,
    })
}

/// `(keyword-parts k)`: an immutable `[namespace name]` tuple.
fn native_keyword_parts(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let (namespace, name) = keyword_components(vm, args, "keyword-parts")?;
    let namespace = namespace.map(str::to_string);
    let name = name.to_string();
    Ok(alloc_parts_tuple(vm, namespace, name))
}

// ----------------------------------------------------------------------
// Exceptions (P12)
// ----------------------------------------------------------------------

/// `(throw x)`: raise `x` (unwrapping an existing exception).
fn native_throw(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let payload = vm.unwrap_exception(args[0]);
    Err(Error::Thrown(payload))
}

/// `(raise kind fmt & args)`: throw `(cons kind (format fmt args...))`.
fn native_raise(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(arity_error_min(2, args.len()));
    }
    let kind = args[0];
    let message = native_format(vm, &args[1..])?;
    let payload = vm.alloc_cons(kind, message);
    Err(Error::Thrown(payload))
}

/// `(ex-kind payload)`: the kind symbol/keyword of a `(kind . detail)` payload.
fn native_ex_kind(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let Some(&payload) = args.first() else {
        return Ok(Value::NIL);
    };
    let payload = vm.unwrap_exception(payload);
    let Value::Ref(id) = payload else {
        return Ok(Value::NIL);
    };
    let car = match vm.heap.get(id) {
        Object::Cons { car, .. } => *car,
        _ => return Ok(Value::NIL),
    };
    let Value::Ref(car_id) = car else {
        return Ok(Value::NIL);
    };
    match vm.heap.get(car_id) {
        Object::Symbol { .. } | Object::Keyword { .. } => Ok(car),
        _ => Ok(Value::NIL),
    }
}

/// `(ex-message payload)`: the detail of a `(kind . detail)` payload.
fn native_ex_message(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let Some(&payload) = args.first() else {
        return Ok(Value::NIL);
    };
    let payload = vm.unwrap_exception(payload);
    let Value::Ref(id) = payload else {
        return Ok(Value::NIL);
    };
    match vm.heap.get(id) {
        Object::Cons { cdr, .. } => Ok(*cdr),
        _ => Ok(Value::NIL),
    }
}

/// `(assert condition)`: a macro that raises kind `assert` when falsey.
fn native_assert(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(arity_error_range(1, 2, args.len()));
    }
    let condition = args[0];
    let message = match args.get(1) {
        Some(&message) => message,
        None => {
            let text = vm.repr(condition);
            vm.alloc_string(format!("assertion failed: {text}"))
        }
    };
    let kind = vm.alloc_symbol("assert");
    let quoted = build_call(vm, "quote", &[kind]);
    let payload = build_call(vm, "cons", &[quoted, message]);
    let raise = build_call(vm, "throw", &[payload]);
    Ok(build_call(vm, "if", &[condition, Value::NIL, raise]))
}

/// `(gc)`: run a collection, returning the number of freed objects.
fn native_gc(vm: &mut Vm, _args: &[Value]) -> Result<Value> {
    let stats = vm.gc();
    Ok(Value::int(stats.freed as i64))
}

/// `(eq a b)`: identity/equivalence equality (D2/D4).
fn native_identity_eq(_vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    Ok(Value::bool(args[0] == args[1]))
}

/// `(cmp a b)`: `-1`, `0`, or `1` (the `Comparable` protocol or numeric order).
fn native_cmp(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    if let Some(value) = vm.try_extension("Comparable", "cmp", args[0], &[args[1]])? {
        return Ok(value);
    }
    if vm.compare(OpCode::Lt, args[0], args[1])? {
        Ok(Value::int(-1))
    } else if vm.compare(OpCode::Gt, args[0], args[1])? {
        Ok(Value::int(1))
    } else {
        Ok(Value::int(0))
    }
}

// ----------------------------------------------------------------------
// Namespaces and modules (P13)
// ----------------------------------------------------------------------

/// The name of a symbol, keyword, or string value.
fn name_string(vm: &Vm, value: Value) -> Option<String> {
    match value {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Symbol { name, .. } | Object::Keyword { name, .. } => Some(name.to_string()),
            Object::String(name) => Some(name.to_string()),
            _ => None,
        },
        _ => None,
    }
}

/// The structured `(namespace, name)` of a constructor argument: parse a
/// string with the shared grammar, or preserve an existing symbol/keyword.
pub(crate) fn name_parts(vm: &Vm, value: Value, what: &str) -> Result<(Option<String>, String)> {
    let error = || {
        Error::exception(
            "type",
            format!("{what} expects a symbol, keyword, or string"),
        )
    };
    match value {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::String(text) => {
                let parsed = crate::naming::parse_qualified(text)
                    .map_err(|err| Error::exception("cast", err.message()))?;
                Ok((
                    parsed.namespace.map(str::to_string),
                    parsed.name.to_string(),
                ))
            }
            Object::Symbol { namespace, name } | Object::Keyword { namespace, name } => Ok((
                namespace.as_ref().map(|ns| ns.as_str().to_string()),
                name.as_str().to_string(),
            )),
            _ => Err(error()),
        },
        _ => Err(error()),
    }
}

/// `(symbol x)`: intern a symbol from a symbol/keyword/string.
fn native_symbol(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let (namespace, name) = name_parts(vm, args[0], "symbol")?;
    Ok(vm.alloc_symbol_parts(namespace.as_deref(), &name))
}

/// `(keyword x)`: intern a keyword from a symbol/keyword/string.
fn native_keyword(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let (namespace, name) = name_parts(vm, args[0], "keyword")?;
    Ok(vm.alloc_keyword_parts(namespace.as_deref(), &name))
}

/// `(read-string source)`: read exactly one form, rejecting trailing input.
fn native_read_string(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let text = match args[0] {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::String(text) => text.to_string(),
            _ => return Err(Error::exception("read", "read-string expects a string")),
        },
        _ => return Err(Error::exception("read", "read-string expects a string")),
    };
    vm.read_one_form(&text)
}

/// Apply `:as`/`:refer`/`:rename` options to `target` namespace.
pub(crate) fn apply_require_options(
    vm: &mut Vm,
    current: ObjId,
    target: ObjId,
    options: &[Value],
) -> Result<()> {
    let mut index = 0;
    while index < options.len() {
        let option = vm
            .unqualified_keyword_name(options[index])
            .ok_or_else(|| Error::exception("require", "expected a require option keyword"))?
            .to_string();
        let Some(&value) = options.get(index + 1) else {
            return Err(Error::exception(
                "require",
                format!(":{option} needs a value"),
            ));
        };
        match option.as_str() {
            "as" => {
                let alias = name_string(vm, value)
                    .ok_or_else(|| Error::exception("require", ":as expects a symbol"))?;
                vm.alias_namespace(current, &alias, target);
            }
            "refer" => {
                let names = vm
                    .sequence_items(value)
                    .ok_or_else(|| Error::exception("require", ":refer expects a vector"))?;
                for name in names {
                    let text = name_string(vm, name).ok_or_else(|| {
                        Error::exception("require", ":refer entries must be symbols")
                    })?;
                    refer_name(vm, current, target, &text, &text)?;
                }
            }
            "rename" => {
                let entries = match value {
                    Value::Ref(id) => vm.map_entries(id),
                    _ => None,
                }
                .ok_or_else(|| Error::exception("require", ":rename expects a map"))?;
                for (old, new) in entries {
                    let old = name_string(vm, old).ok_or_else(|| {
                        Error::exception("require", ":rename keys must be symbols")
                    })?;
                    let new = name_string(vm, new).ok_or_else(|| {
                        Error::exception("require", ":rename values must be symbols")
                    })?;
                    refer_name(vm, current, target, &old, &new)?;
                }
            }
            other => {
                return Err(Error::exception(
                    "require",
                    format!("unknown require option: :{other}"),
                ))
            }
        }
        index += 2;
    }
    Ok(())
}

/// Refer the Var `source_name` in `target` into `current` as `local_name`.
fn refer_name(
    vm: &mut Vm,
    current: ObjId,
    target: ObjId,
    source_name: &str,
    local_name: &str,
) -> Result<()> {
    let var = vm
        .find_var(target, source_name)
        .or_else(|| vm.resolve_var_in(target, source_name))
        .ok_or_else(|| {
            Error::exception(
                "require",
                format!(
                    "{} is not defined in {}",
                    source_name,
                    vm.namespace_name(target)
                ),
            )
        })?;
    vm.refer_var(current, local_name, var);
    Ok(())
}

/// `(require name options...)`.
fn native_require(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(arity_error_min(1, args.len()));
    }
    let name = name_string(vm, args[0])
        .ok_or_else(|| Error::exception("require", "module name must be a symbol"))?;
    let target = vm.require(&name)?;
    let current = vm.current_namespace();
    apply_require_options(vm, current, target, &args[1..])?;
    Ok(Value::object(target))
}

/// `(in-ns name)`: create/switch the current namespace.
fn native_in_ns(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let name = name_string(vm, args[0])
        .ok_or_else(|| Error::exception("syntax", "in-ns expects a symbol"))?;
    let namespace = vm.ensure_namespace(&name);
    vm.set_current_namespace(namespace);
    Ok(Value::object(namespace))
}

/// `(alias alias target)`: install an alias in the current namespace.
fn native_alias(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    let alias = name_string(vm, args[0])
        .ok_or_else(|| Error::exception("syntax", "alias expects a symbol"))?;
    let target = vm.namespace_from_value(args[1])?;
    let current = vm.current_namespace();
    vm.alias_namespace(current, &alias, target);
    Ok(Value::NIL)
}

/// `(refer target name...)`: refer Vars into the current namespace.
fn native_refer(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(arity_error_min(1, args.len()));
    }
    let target = vm.namespace_from_value(args[0])?;
    let current = vm.current_namespace();
    for &name_value in &args[1..] {
        let name = name_string(vm, name_value)
            .ok_or_else(|| Error::exception("syntax", "refer expects symbol names"))?;
        refer_name(vm, current, target, &name, &name)?;
    }
    Ok(Value::NIL)
}

/// `(eval form)` / `(eval form namespace)`.
fn native_eval(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() || args.len() > 2 {
        return Err(arity_error_range(1, 2, args.len()));
    }
    let form = args[0];
    let namespace = match args.get(1) {
        None => vm.current_namespace(),
        Some(&value) => vm.namespace_from_value(value)?,
    };
    vm.eval_form(form, namespace)
}

fn native_format(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.is_empty() {
        return Err(arity_error_min(1, args.len()));
    }
    let template = args[0];
    let template = match template {
        Value::Ref(id) => match vm.heap.get(id) {
            Object::String(text) => text.to_string(),
            _ => {
                return Err(Error::exception(
                    "format",
                    "format template must be a String",
                ))
            }
        },
        _ => {
            return Err(Error::exception(
                "format",
                "format template must be a String",
            ))
        }
    };
    let mut out = String::new();
    let mut rest = &args[1..];
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some(spec @ ('s' | 'r')) => {
                let Some(arg) = rest.first().copied() else {
                    return Err(Error::exception(
                        "format",
                        format!("missing format argument for %{spec}"),
                    ));
                };
                rest = &rest[1..];
                if spec == 's' {
                    out.push_str(&vm.string_form(arg));
                } else {
                    out.push_str(&vm.repr(arg));
                }
            }
            Some(other) => {
                return Err(Error::exception(
                    "format",
                    format!("unknown format specifier %{other}"),
                ))
            }
            None => {
                return Err(Error::exception(
                    "format",
                    "dangling % at end of format string",
                ))
            }
        }
    }
    Ok(vm.alloc_string(out))
}

/// Build `(fn [v] (op v delta))` for `inc!`/`dec!`.
fn build_step_function(vm: &mut Vm, op: &str, delta: i64) -> Value {
    let param = vm.fresh_symbol("step");
    let params = vm.alloc_vector(vec![param]);
    let body = build_call(vm, op, &[param, Value::int(delta)]);
    build_call(vm, "fn", &[params, body])
}

/// `(swap-ref! target f & args)`: evaluate `target` once to a `Reference` and
/// set it to `(f (deref target) args...)`.
fn native_swap_ref(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(arity_error_min(2, args.len()));
    }
    let place = args[0];
    let function = args[1];
    let extra = &args[2..];
    let reference = vm.fresh_symbol("swap");
    let current = build_call(vm, "deref", &[reference]);
    let mut call_args = Vec::with_capacity(1 + extra.len());
    call_args.push(current);
    call_args.extend_from_slice(extra);
    let new_value = build_call_with_head(vm, function, &call_args);
    let set_ref = build_call(vm, "set-ref!", &[reference, new_value]);
    let binding = vm.alloc_vector(vec![reference, place]);
    Ok(build_call(vm, "let", &[binding, set_ref]))
}

/// `(swap! sym f & args)`: rebind the binding `sym` to `(f sym args...)`. The
/// target must be a symbol; use `swap-ref!` to write through a `Reference`.
fn native_swap(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(arity_error_min(2, args.len()));
    }
    let place = args[0];
    if vm.symbol_parts(place).is_none() {
        return Err(Error::exception(
            "syntax",
            "swap! target must be a binding symbol; use swap-ref! to write through a Reference",
        ));
    }
    let function = args[1];
    let extra = &args[2..];
    let mut call_args = Vec::with_capacity(1 + extra.len());
    call_args.push(place);
    call_args.extend_from_slice(extra);
    let new_value = build_call_with_head(vm, function, &call_args);
    Ok(build_call(vm, "set!", &[place, new_value]))
}

/// `(inc! sym)`: `swap!` with `+ 1`.
fn native_inc(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if vm.symbol_parts(args[0]).is_none() {
        return Err(Error::exception(
            "syntax",
            "inc! target must be a binding symbol; use inc-ref! to update a Reference",
        ));
    }
    let function = build_step_function(vm, "+", 1);
    Ok(build_call(vm, "swap!", &[args[0], function]))
}

/// `(inc-ref! target)`: `swap-ref!` with `+ 1`.
fn native_inc_ref(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let function = build_step_function(vm, "+", 1);
    Ok(build_call(vm, "swap-ref!", &[args[0], function]))
}

/// `(dec! sym)`: `swap!` with `- 1`.
fn native_dec(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    if vm.symbol_parts(args[0]).is_none() {
        return Err(Error::exception(
            "syntax",
            "dec! target must be a binding symbol; use dec-ref! to update a Reference",
        ));
    }
    let function = build_step_function(vm, "-", 1);
    Ok(build_call(vm, "swap!", &[args[0], function]))
}

/// `(dec-ref! target)`: `swap-ref!` with `- 1`.
fn native_dec_ref(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let function = build_step_function(vm, "-", 1);
    Ok(build_call(vm, "swap-ref!", &[args[0], function]))
}

fn fold_arith(vm: &mut Vm, op: OpCode, args: &[Value], identity: Value) -> Result<Value> {
    if args.is_empty() {
        return Ok(identity);
    }
    let mut acc = args[0];
    for arg in &args[1..] {
        acc = vm.binary(op, acc, *arg)?;
    }
    Ok(acc)
}

fn native_add(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    fold_arith(vm, OpCode::Add, args, Value::int(0))
}

fn native_mul(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    fold_arith(vm, OpCode::Mul, args, Value::int(1))
}

fn native_sub(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    match args {
        [] => Err(Error::exception("arity", "- expects at least one argument")),
        [only] => vm.neg(*only),
        [first, rest @ ..] => {
            let mut acc = *first;
            for arg in rest {
                acc = vm.binary(OpCode::Sub, acc, *arg)?;
            }
            Ok(acc)
        }
    }
}

fn native_div(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() < 2 {
        return Err(Error::exception(
            "arity",
            "/ expects at least two arguments",
        ));
    }
    fold_arith(vm, OpCode::Div, args, Value::int(1))
}

fn native_mod(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    vm.binary(OpCode::Mod, args[0], args[1])
}

fn native_eq(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    for pair in args.windows(2) {
        if !vm.equal_value(pair[0], pair[1])? {
            return Ok(Value::bool(false));
        }
    }
    Ok(Value::bool(true))
}

fn native_neq(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    match native_eq(vm, args)? {
        Value::Bool(value) => Ok(Value::bool(!value)),
        _ => Ok(Value::bool(false)),
    }
}

fn native_compare(vm: &mut Vm, op: OpCode, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    Ok(Value::bool(vm.compare(op, args[0], args[1])?))
}

fn native_lt(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    native_compare(vm, OpCode::Lt, args)
}

fn native_le(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    native_compare(vm, OpCode::Le, args)
}

fn native_gt(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    native_compare(vm, OpCode::Gt, args)
}

fn native_ge(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    native_compare(vm, OpCode::Ge, args)
}

fn native_not(_vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    Ok(Value::bool(!truthy(args[0])))
}

fn native_cons(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 2 {
        return Err(arity_error(2, args.len()));
    }
    Ok(vm.alloc_cons(args[0], args[1]))
}

fn native_car(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    match args[0] {
        Value::Nil => Ok(Value::NIL),
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Cons { car, .. } => Ok(*car),
            other => Err(Error::exception(
                "car",
                format!("car expects a Cons, got {}", other.kind()),
            )),
        },
        other => Err(Error::exception(
            "car",
            format!("car expects a Cons, got {}", vm.type_name(other)),
        )),
    }
}

fn native_cdr(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    match args[0] {
        Value::Nil => Ok(Value::NIL),
        Value::Ref(id) => match vm.heap.get(id) {
            Object::Cons { cdr, .. } => Ok(*cdr),
            other => Err(Error::exception(
                "cdr",
                format!("cdr expects a Cons, got {}", other.kind()),
            )),
        },
        other => Err(Error::exception(
            "cdr",
            format!("cdr expects a Cons, got {}", vm.type_name(other)),
        )),
    }
}

fn native_list(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    Ok(build_list(vm, args))
}

/// `(reverse coll)`: return a list with the elements of `coll` reversed.
fn native_reverse(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    if args.len() != 1 {
        return Err(arity_error(1, args.len()));
    }
    let items = vm.iterable_items(args[0]).ok_or_else(|| {
        Error::exception(
            "reverse",
            format!("cannot reverse a {}", vm.type_name(args[0])),
        )
    })?;
    Ok(build_list(vm, &items.into_iter().rev().collect::<Vec<_>>()))
}

fn native_vector(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    Ok(vm.alloc_vector(args.to_vec()))
}

fn native_tuple(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    Ok(vm.alloc_tuple(args.to_vec()))
}

fn native_buffer(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let mut bytes = Vec::new();
    for arg in args {
        match arg {
            Value::Int(i) if (0..=255).contains(i) => bytes.push(*i as u8),
            Value::Ref(id) => match vm.heap.get(*id) {
                Object::String(text) => bytes.extend_from_slice(text.as_bytes()),
                Object::Buffer(existing) => bytes.extend_from_slice(existing),
                other => {
                    return Err(Error::exception(
                        "buffer",
                        format!("buffer expects integers or strings, got {}", other.kind()),
                    ))
                }
            },
            other => {
                return Err(Error::exception(
                    "buffer",
                    format!(
                        "buffer expects integers or strings, got {}",
                        vm.type_name(*other)
                    ),
                ))
            }
        }
    }
    Ok(vm.alloc_buffer(bytes))
}

/// Build `(do body...)`.
fn build_do(vm: &mut Vm, body: &[Value]) -> Value {
    let mut items = Vec::with_capacity(body.len() + 1);
    items.push(vm.alloc_symbol("do"));
    items.extend_from_slice(body);
    build_list(vm, &items)
}

fn binding_vector(args: &[Value], _name: &str) -> Result<Value> {
    args.first()
        .copied()
        .ok_or_else(|| arity_error_min(1, args.len()))
}

fn native_when_let(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let bindings = binding_vector(args, "when-let")?;
    let body = build_do(vm, &args[1..]);
    Ok(build_call(vm, "if-let", &[bindings, body]))
}

fn native_while_let(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let bindings = binding_vector(args, "while-let")?;
    let mut body = args[1..].to_vec();
    body.push(Value::bool(true));
    let then = build_do(vm, &body);
    let test = build_call(vm, "if-let", &[bindings, then, Value::bool(false)]);
    Ok(build_call(vm, "while", &[test]))
}

fn native_when_match(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let bindings = binding_vector(args, "when-match")?;
    let body = build_do(vm, &args[1..]);
    Ok(build_call(vm, "if-match", &[bindings, body]))
}

fn native_while_match(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    let bindings = binding_vector(args, "while-match")?;
    let mut body = args[1..].to_vec();
    body.push(Value::bool(true));
    let then = build_do(vm, &body);
    let test = build_call(vm, "if-match", &[bindings, then, Value::bool(false)]);
    Ok(build_call(vm, "while", &[test]))
}

/// Build a `cond`-style chain of `form` clauses (`[bindings] result ... else`).
fn cond_chain(vm: &mut Vm, form: &str, clauses: &[Value]) -> Result<Value> {
    if clauses.is_empty() {
        return Err(arity_error_min(1, clauses.len()));
    }
    if clauses.len() % 2 == 0 {
        return Err(Error::exception(
            "syntax",
            format!("{form} chain needs [bindings] result pairs and a final else form"),
        ));
    }
    if clauses.len() == 1 {
        return Ok(clauses[0]);
    }
    let rest = cond_chain(vm, form, &clauses[2..])?;
    Ok(build_call(vm, form, &[clauses[0], clauses[1], rest]))
}

fn native_cond_let(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    cond_chain(vm, "if-let", args)
}

fn native_cond_match(vm: &mut Vm, args: &[Value]) -> Result<Value> {
    cond_chain(vm, "if-match", args)
}

pub(crate) fn truthy(value: Value) -> bool {
    !matches!(value, Value::Nil | Value::Bool(false))
}

pub(crate) fn arity_error(expected: usize, actual: usize) -> Error {
    Error::exception(
        "arity",
        format!("expected {expected} arguments, got {actual}"),
    )
}

/// An `arity` error for a call needing at least `min` arguments.
pub(crate) fn arity_error_min(min: usize, actual: usize) -> Error {
    Error::exception(
        "arity",
        format!("expected at least {min} arguments, got {actual}"),
    )
}

/// An `arity` error for a call needing between `min` and `max` arguments.
pub(crate) fn arity_error_range(min: usize, max: usize, actual: usize) -> Error {
    Error::exception(
        "arity",
        format!("expected {min} to {max} arguments, got {actual}"),
    )
}

/// Whether `count` arguments satisfy a prototype's arity.
fn arity_ok(proto: &FunctionProto, count: usize) -> bool {
    if count < proto.arity as usize {
        return false;
    }
    proto.variadic || count <= proto.max_arity as usize
}

fn arity_error_for(proto: &FunctionProto, actual: usize) -> Error {
    if proto.variadic {
        Error::exception(
            "arity",
            format!("expected at least {} arguments, got {actual}", proto.arity),
        )
    } else if proto.max_arity > proto.arity {
        Error::exception(
            "arity",
            format!(
                "expected {} to {} arguments, got {actual}",
                proto.arity, proto.max_arity
            ),
        )
    } else {
        arity_error(proto.arity as usize, actual)
    }
}

fn int_binary(op: OpCode, x: i64, y: i64) -> Result<Value> {
    let value = match op {
        OpCode::Add => x.wrapping_add(y),
        OpCode::Sub => x.wrapping_sub(y),
        OpCode::Mul => x.wrapping_mul(y),
        OpCode::Div => {
            if y == 0 {
                return Err(Error::exception("div", "division by zero"));
            }
            x.wrapping_div(y)
        }
        OpCode::Mod => {
            if y == 0 {
                return Err(Error::exception("mod", "modulo by zero"));
            }
            x.wrapping_rem(y)
        }
        _ => unreachable!("not a binary arithmetic opcode"),
    };
    Ok(Value::int(value))
}

fn uint_binary(op: OpCode, x: u64, y: u64) -> Result<Value> {
    let value = match op {
        OpCode::Add => x.wrapping_add(y),
        OpCode::Sub => x.wrapping_sub(y),
        OpCode::Mul => x.wrapping_mul(y),
        OpCode::Div => {
            if y == 0 {
                return Err(Error::exception("div", "division by zero"));
            }
            x / y
        }
        OpCode::Mod => {
            if y == 0 {
                return Err(Error::exception("mod", "modulo by zero"));
            }
            x % y
        }
        _ => unreachable!("not a binary arithmetic opcode"),
    };
    Ok(Value::uint(value))
}

fn float_binary(op: OpCode, x: f64, y: f64) -> Result<Value> {
    let value = match op {
        OpCode::Add => x + y,
        OpCode::Sub => x - y,
        OpCode::Mul => x * y,
        OpCode::Div => {
            if y == 0.0 {
                return Err(Error::exception("div", "division by zero"));
            }
            x / y
        }
        OpCode::Mod => {
            if y == 0.0 {
                return Err(Error::exception("mod", "modulo by zero"));
            }
            x % y
        }
        _ => unreachable!("not a binary arithmetic opcode"),
    };
    Ok(Value::float(value))
}

fn arithmetic_method(op: OpCode) -> Option<&'static str> {
    match op {
        OpCode::Add => Some("add"),
        OpCode::Sub => Some("sub"),
        OpCode::Mul => Some("mul"),
        OpCode::Div => Some("div"),
        OpCode::Mod => Some("mod"),
        _ => None,
    }
}

fn ordering_matches(op: OpCode, ordering: Ordering) -> bool {
    match op {
        OpCode::Lt => ordering == Ordering::Less,
        OpCode::Le => ordering != Ordering::Greater,
        OpCode::Gt => ordering == Ordering::Greater,
        OpCode::Ge => ordering != Ordering::Less,
        _ => false,
    }
}

fn numeric_cmp(lhs: Value, rhs: Value) -> Option<Ordering> {
    match (lhs, rhs) {
        (Value::Int(x), Value::Int(y)) => Some(x.cmp(&y)),
        (Value::UInt(x), Value::UInt(y)) => Some(x.cmp(&y)),
        (Value::Int(x), Value::UInt(y)) => Some(if x < 0 {
            Ordering::Less
        } else {
            (x as u64).cmp(&y)
        }),
        (Value::UInt(x), Value::Int(y)) => Some(if y < 0 {
            Ordering::Greater
        } else {
            x.cmp(&(y as u64))
        }),
        (Value::Float(x), Value::Float(y)) => Some(float_cmp(x, y)),
        (Value::Int(x), Value::Float(y)) => Some(float_cmp(x as f64, y)),
        (Value::Float(x), Value::Int(y)) => Some(float_cmp(x, y as f64)),
        (Value::UInt(x), Value::Float(y)) => Some(float_cmp(x as f64, y)),
        (Value::Float(x), Value::UInt(y)) => Some(float_cmp(x, y as f64)),
        _ => None,
    }
}

/// Total order for floats per D4: NaN sorts after all numbers and equals
/// itself.
fn float_cmp(x: f64, y: f64) -> Ordering {
    match x.partial_cmp(&y) {
        Some(ordering) => ordering,
        None => match (x.is_nan(), y.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => Ordering::Equal,
        },
    }
}

fn format_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let text = format!("{f:?}");
    if text.contains('.') || text.contains('e') || text.contains('E') {
        text
    } else {
        format!("{text}.0")
    }
}

fn format_char(c: char) -> String {
    match c {
        '\n' => "#\\newline".to_string(),
        '\t' => "#\\tab".to_string(),
        '\r' => "#\\return".to_string(),
        ' ' => "#\\space".to_string(),
        '\0' => "#\\nul".to_string(),
        '\u{8}' => "#\\backspace".to_string(),
        '\u{c}' => "#\\formfeed".to_string(),
        c => format!("#\\{c}"),
    }
}

fn format_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\u{b}' => out.push_str("\\v"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval(source: &str) -> Result<Value> {
        let mut vm = Vm::new();
        vm.eval_str(source)
    }

    fn eval_ok(source: &str) -> Value {
        eval(source).unwrap_or_else(|err| panic!("failed to evaluate {source:?}: {err}"))
    }

    fn eval_repr(source: &str) -> String {
        let mut vm = Vm::new();
        let value = vm
            .eval_str(source)
            .unwrap_or_else(|err| panic!("failed to evaluate {source:?}: {err}"));
        vm.repr(value)
    }

    #[test]
    fn literals_and_self_evaluating_values() {
        assert_eq!(eval_ok("nil"), Value::NIL);
        assert_eq!(eval_ok("true"), Value::bool(true));
        assert_eq!(eval_ok("42"), Value::int(42));
        assert_eq!(eval_ok("3u"), Value::uint(3));
        assert_eq!(eval_ok("1.5"), Value::float(1.5));
        assert_eq!(eval_ok("#\\a"), Value::char('a'));
        assert_eq!(eval_repr("\"hi\""), "\"hi\"");
        assert_eq!(eval_repr(":key"), ":key");
    }

    #[test]
    fn arithmetic() {
        assert_eq!(eval_ok("(+ 1 2)"), Value::int(3));
        assert_eq!(eval_ok("(+ 1 2 3 4)"), Value::int(10));
        assert_eq!(eval_ok("(+)"), Value::int(0));
        assert_eq!(eval_ok("(- 5)"), Value::int(-5));
        assert_eq!(eval_ok("(- 10 3 2)"), Value::int(5));
        assert_eq!(eval_ok("(*)"), Value::int(1));
        assert_eq!(eval_ok("(* 2 3 4)"), Value::int(24));
        assert_eq!(eval_ok("(/ 7 2)"), Value::int(3));
        assert_eq!(eval_ok("(mod 7 3)"), Value::int(1));
        assert_eq!(eval_ok("(+ 1.5 2)"), Value::float(3.5));
        assert_eq!(eval_ok("(* 2u 3u)"), Value::uint(6));
    }

    #[test]
    fn arithmetic_wraps_and_reports_division_errors() {
        assert_eq!(eval_ok("(+ 9223372036854775807 1)"), Value::int(i64::MIN));
        assert_eq!(eval_ok("(- -9223372036854775808 1)"), Value::int(i64::MAX));

        for (source, kind) in [("(/ 1 0)", "div"), ("(mod 1 0)", "mod")] {
            let err = eval(source).expect_err("expected an error");
            assert_eq!(err.kind(), kind, "source {source:?}");
        }
    }

    #[test]
    fn mixed_int_uint_arithmetic_is_a_cast_error() {
        let err = eval("(+ 1 1u)").expect_err("expected a cast error");
        assert_eq!(err.kind(), "cast");
    }

    #[test]
    fn comparison_and_equality() {
        assert_eq!(eval_ok("(< 1 2)"), Value::bool(true));
        assert_eq!(eval_ok("(<= 2 2)"), Value::bool(true));
        assert_eq!(eval_ok("(> 1 2)"), Value::bool(false));
        assert_eq!(eval_ok("(>= 2 3)"), Value::bool(false));
        assert_eq!(eval_ok("(= 1 1)"), Value::bool(true));
        assert_eq!(eval_ok("(= 1 2)"), Value::bool(false));
        assert_eq!(eval_ok("(= 1 1 1)"), Value::bool(true));
        assert_eq!(eval_ok("(= 1 1 2)"), Value::bool(false));
        assert_eq!(eval_ok("(not= 1 2)"), Value::bool(true));
        assert_eq!(eval_ok("(= 1 1.0)"), Value::bool(false));
        assert_eq!(eval_ok("(< 1.5 2)"), Value::bool(true));
        assert_eq!(eval_ok("(not false)"), Value::bool(true));
    }

    #[test]
    fn control_flow() {
        assert_eq!(eval_ok("(if true 1 2)"), Value::int(1));
        assert_eq!(eval_ok("(if false 1 2)"), Value::int(2));
        assert_eq!(eval_ok("(if false 1)"), Value::NIL);
        assert_eq!(eval_ok("(do 1 2 3)"), Value::int(3));
        assert_eq!(eval_ok("(do)"), Value::NIL);
        // 0 and empty collections are truthy.
        assert_eq!(eval_ok("(if 0 1 2)"), Value::int(1));
        assert_eq!(eval_ok("(while false 1)"), Value::NIL);
    }

    #[test]
    fn while_compiles_and_returns_nil() {
        assert_eq!(eval_ok("(while false 1)"), Value::NIL);
        assert_eq!(eval_ok("(do (while false (do 1 2)) 99)"), Value::int(99));
        let mut vm = Vm::new();
        let text = vm.disassemble_str("(while false 1)").expect("disassemble");
        assert!(
            text.contains("JMP"),
            "while should compile to a jump: {text}"
        );
    }

    #[test]
    fn bytecode_loop_accumulates() {
        // Hand-built prototype: sum 10 + 9 + ... + 1 with a register counter.
        use crate::bytecode::encode;
        let code = vec![
            encode(OpCode::LoadI, 0, 10, 0), // R0 = 10
            encode(OpCode::LoadI, 1, 0, 0),  // R1 = 0
            encode(OpCode::LoadI, 2, 1, 0),  // R2 = 1
            // loop (pc 3)
            encode(OpCode::LoadI, 3, 0, 0),     // R3 = 0
            encode(OpCode::Eq, 4, 0, 3),        // R4 = (R0 == 0)
            encode(OpCode::JmpIf, 4, 3, 0),     // if R4 -> end (pc 9)
            encode(OpCode::Add, 1, 1, 0),       // R1 += R0
            encode(OpCode::Sub, 0, 0, 2),       // R0 -= 1
            encode(OpCode::Jmp, 0, 0xFA, 0xFF), // -> pc 3 (offset -6)
            encode(OpCode::Return, 1, 1, 0),
        ];
        let proto = Rc::new(FunctionProto {
            name: Some("loop".into()),
            arity: 0,
            max_arity: 0,
            variadic: false,
            max_registers: 5,
            constants: vec![],
            code,
            upvalue_specs: vec![],
            protos: vec![],
            handlers: vec![],
        });
        let mut vm = Vm::new();
        let value = vm.execute(proto).expect("loop should run");
        assert_eq!(value, Value::int(55));
    }

    #[test]
    fn quote_and_collections() {
        assert_eq!(eval_repr("'foo"), "foo");
        assert_eq!(eval_repr("'(1 2 3)"), "(1 2 3)");
        assert_eq!(eval_repr("[1 (+ 1 1) 3]"), "[1 2 3]");
        assert_eq!(eval_repr("{:a (+ 1 1)}"), "{:a 2}");
    }

    #[test]
    fn functions_and_calls() {
        assert_eq!(eval_ok("((fn [x] (+ x 1)) 41)"), Value::int(42));
        assert_eq!(eval_ok("((fn [] 7))"), Value::int(7));
        assert_eq!(eval_ok("((fn [x y] (- x y)) 10 4)"), Value::int(6));
    }

    #[test]
    fn closures_capture_enclosing_locals() {
        assert_eq!(eval_ok("(((fn [x] (fn [y] (+ x y))) 2) 3)"), Value::int(5));
        assert_eq!(
            eval_ok("((((fn [x] (fn [y] (fn [z] (+ x (+ y z))))) 1) 2) 3)"),
            Value::int(6)
        );
    }

    #[test]
    fn arity_mismatch_is_reported() {
        let err = eval("((fn [x] x) 1 2)").expect_err("expected an arity error");
        assert_eq!(err.kind(), "arity");
    }

    #[test]
    fn wrong_arity_raises_arity() {
        for source in [
            "(macroexpand-1)",
            "(macroexpand-1 'a 'b 'c)",
            "(macroexpand)",
            "(macroexpand 'a 'b 'c)",
            "(with-gensyms)",
            "(def-)",
            "(def- x 1 2)",
            "(defn)",
            "(defn f)",
            "(apply)",
            "(slice)",
            "(slice @[1])",
            "(slice @[1] 0 1 2)",
            "(throw)",
            "(throw 1 2)",
            "(raise 'x)",
            "(assert)",
            "(assert true \"ok\" :extra)",
            "(read-string)",
            "(read-string \"1\" \"2\")",
            "(require)",
            "(in-ns)",
            "(in-ns 'a 'b)",
            "(refer)",
            "(eval)",
            "(eval 'a 'user 'x)",
            "(format)",
            "(swap!)",
            "(swap! r)",
            "(swap-ref!)",
            "(swap-ref! r)",
            "(inc!)",
            "(inc! a b)",
            "(inc-ref!)",
            "(inc-ref! a b)",
            "(dec!)",
            "(dec! a b)",
            "(dec-ref!)",
            "(dec-ref! a b)",
            "(when-let)",
            "(while-let)",
            "(when-match)",
            "(while-match)",
            "(cond-let)",
            "(cond-match)",
            "(defprotocol)",
            "(extend-type A B)",
            "(deftype A)",
            "(deftype A B C D)",
            // Built-in callables take a fixed number of arguments.
            "(:k)",
            "({:a 1})",
            "(@[1 2])",
            "([1 2])",
            "({:a 1} :a :b)",
            "(@[1 2] 0 1)",
            "(Vector)",
            "(Vector @[1] @[2])",
            "(do (defprotocol ArityP (arity-m [x])) (arity-m))",
        ] {
            assert_eq!(eval(source).unwrap_err().kind(), "arity", "{source}");
        }
    }

    #[test]
    fn protocol_fallback_is_reached_for_non_numeric_operands() {
        let err = eval("(+ \"a\" 1)").expect_err("expected a protocol error");
        assert_eq!(err.kind(), "protocol");
    }

    #[test]
    fn unbound_symbol_is_reported() {
        let err = eval("nope").expect_err("expected an error");
        assert_eq!(err.kind(), "syntax");
    }

    #[test]
    fn tail_calls_reuse_frames() {
        let source = "((fn [self n acc] (if (= n 0) acc (self self (- n 1) (+ acc 1)))) \
                      (fn [self n acc] (if (= n 0) acc (self self (- n 1) (+ acc 1)))) \
                      1000000 0)";
        let mut vm = Vm::new();
        let value = vm.eval_str(source).expect("tail loop should run");
        assert_eq!(value, Value::int(1000000));
        assert!(
            vm.peak_frames() <= 2,
            "tail calls must reuse frames, peak was {}",
            vm.peak_frames()
        );
    }

    #[test]
    fn non_tail_recursion_unwinds() {
        let source = "((fn [self n] (if (= n 0) 0 (+ 1 (self self (- n 1))))) \
                      (fn [self n] (if (= n 0) 0 (+ 1 (self self (- n 1))))) \
                      1000)";
        let mut vm = Vm::new();
        let value = vm.eval_str(source).expect("recursion should run");
        assert_eq!(value, Value::int(1000));
        assert!(
            vm.peak_frames() > 2,
            "non-tail recursion should nest frames"
        );
    }

    #[test]
    fn disassembly_is_available() {
        let mut vm = Vm::new();
        let text = vm.disassemble_str("(+ 1 2)").expect("disassemble");
        assert!(text.contains("function <main>"));
        assert!(text.contains("ADD"));
    }

    #[test]
    fn def_creates_and_updates_a_var() {
        assert_eq!(eval_ok("(do (def x 1) x)"), Value::int(1));
        assert_eq!(eval_ok("(do (def x 1) (def x 2) x)"), Value::int(2));
    }

    #[test]
    fn defn_defines_a_callable_function() {
        assert_eq!(eval_ok("(do (defn f [x] (* x x)) (f 9))"), Value::int(81));
        assert_eq!(
            eval_ok("(do (defn fact [n] (if (= n 0) 1 (* n (fact (- n 1))))) (fact 10))"),
            Value::int(3628800)
        );
    }

    #[test]
    fn closures_survive_frame_return() {
        assert_eq!(eval_ok("(((fn [x] (fn [y] (+ x y))) 2) 3)"), Value::int(5));
        assert_eq!(
            eval_ok("(do (defn make-adder [x] (fn [y] (+ x y))) ((make-adder 10) 5))"),
            Value::int(15)
        );
    }

    #[test]
    fn let_binds_left_to_right_with_shadowing() {
        assert_eq!(eval_ok("(let [x 1 y (+ x 1)] y)"), Value::int(2));
        assert_eq!(eval_ok("(let [x 1] (let [x 2] x))"), Value::int(2));
        assert_eq!(eval_ok("(let [x 1] (let [y x] y))"), Value::int(1));
    }

    #[test]
    fn locals_shadow_vars() {
        assert_eq!(eval_ok("(do (def x 1) ((fn [x] x) 2))"), Value::int(2));
        assert_eq!(eval_ok("(do (def x 1) (let [x 2] x))"), Value::int(2));
    }

    #[test]
    fn while_can_mutate_a_var() {
        assert_eq!(
            eval_ok("(do (def n 0) (while (< n 3) (def n (+ n 1))) n)"),
            Value::int(3)
        );
    }

    #[test]
    fn qualified_names_resolve_across_namespaces() {
        assert_eq!(eval_ok("(do (ns a) (def x 1) (ns b) a/x)"), Value::int(1));
        assert_eq!(
            eval_ok("(do (ns a) (def x 1) (ns b) (def x 2) (+ a/x x))"),
            Value::int(3)
        );
    }

    #[test]
    fn upvalues_are_closed_when_let_scope_exits() {
        // `g` captures `y`; the second `let` reuses the register, so the
        // upvalue must have been closed when the first `let` exited.
        let source = "(do (defn f [x] (do (def g (let [y (+ x 1)] (fn [z] (+ y z)))) \
                      (let [w (* x 100)] (g 5)))) (f 10))";
        assert_eq!(eval_ok(source), Value::int(16));
    }

    #[test]
    fn vector_and_map_literals_with_let_bindings() {
        assert_eq!(eval_repr("(let [y 5] [y (+ y 1)])"), "[5 6]");
        assert_eq!(eval_repr("(let [y 5] {:a y :b (+ y 1)})"), "{:a 5 :b 6}");
    }

    #[test]
    fn symbol_parameters_do_not_allocate() {
        let mut vm = Vm::new();
        let setup = vm.read_all("(defn add [a b] (+ a b))").unwrap();
        let setup_proto = crate::compiler::compile_program(&mut vm, &setup).unwrap();
        vm.execute(setup_proto).unwrap();

        let call_forms = vm.read_all("(add 3 4)").unwrap();
        let call_proto = crate::compiler::compile_program(&mut vm, &call_forms).unwrap();

        let before = vm.allocation_count();
        assert_eq!(vm.execute(call_proto.clone()).unwrap(), Value::int(7));
        assert_eq!(
            vm.allocation_count(),
            before,
            "symbol binding must not allocate"
        );
        assert_eq!(vm.execute(call_proto).unwrap(), Value::int(7));
        assert_eq!(vm.allocation_count(), before);
    }

    #[test]
    fn literal_patterns_match_by_value() {
        assert_eq!(eval_repr("(let [5 5] :ok)"), ":ok");
        assert_eq!(eval_repr("(let [\"a\" \"a\"] :ok)"), ":ok");
        assert_eq!(eval_repr("(let [[1 b] [1 2]] b)"), "2");
        assert_eq!(eval("(let [5 6] :ok)").unwrap_err().kind(), "bind");
        assert_eq!(eval("(let [\"a\" \"b\"] :ok)").unwrap_err().kind(), "bind");
    }

    #[test]
    fn vector_patterns() {
        assert_eq!(eval_ok("(let [[a b] [1 2]] (+ a b))"), Value::int(3));
        assert_eq!(eval_repr("(let [[a b & rest] [1 2 3 4]] rest)"), "(3 4)");
        assert_eq!(eval_ok("(let [[a] [1 2 3]] a)"), Value::int(1));
        assert_eq!(eval("(let [[a b] [1]] a)").unwrap_err().kind(), "bind");
        assert_eq!(eval("(let [[a] 5] a)").unwrap_err().kind(), "bind");
    }

    #[test]
    fn opt_patterns_with_defaults_and_flags() {
        assert_eq!(eval_ok("(let [[a &opt (b 9)] [1]] b)"), Value::int(9));
        assert_eq!(eval_ok("(let [[a &opt (b 9)] [1 2]] b)"), Value::int(2));
        assert_eq!(
            eval_ok("(let [[a &opt (b 9 b?)] [1]] b?)"),
            Value::bool(false)
        );
        assert_eq!(
            eval_ok("(let [[a &opt (b 9 b?)] [1 2]] b?)"),
            Value::bool(true)
        );
        // A default can reference an earlier binding.
        assert_eq!(
            eval_ok("(let [[a &opt (b (+ a 1))] [10]] b)"),
            Value::int(11)
        );
    }

    #[test]
    fn type_head_patterns() {
        assert_eq!(eval_ok("(let [[a (Int b)] [1 2]] (+ a b))"), Value::int(3));
        assert_eq!(
            eval("(let [[a (String b)] [1 2]] a)").unwrap_err().kind(),
            "bind"
        );
    }

    #[test]
    fn if_let_and_if_match() {
        assert_eq!(eval_ok("(if-let [x 5] x 0)"), Value::int(5));
        assert_eq!(eval_ok("(if-let [x nil] x 0)"), Value::int(0));
        assert_eq!(eval_ok("(if-let [x false] x 0)"), Value::int(0));
        assert_eq!(eval_ok("(if-match [[a b] [1 2]] (+ a b) 0)"), Value::int(3));
        assert_eq!(eval_ok("(if-match [[a b] [1]] (+ a b) 0)"), Value::int(0));
        // `if-let` does not treat a binding error as "no match".
        assert_eq!(eval("(if-let [[a b] [1]] a 0)").unwrap_err().kind(), "bind");
    }

    #[test]
    fn function_parameter_patterns() {
        assert_eq!(eval_ok("((fn [[a b]] (+ a b)) [1 2])"), Value::int(3));
        assert_eq!(eval_ok("((fn [a [b c]] (+ a b c)) 1 [2 3])"), Value::int(6));
        assert_eq!(eval("((fn [[a b]] a) [1])").unwrap_err().kind(), "bind");
    }

    // ------------------------------------------------------------------
    // P7 tests: macros, quasiquote, variadic parameters
    // ------------------------------------------------------------------

    #[test]
    fn if_without_else_keeps_then_value() {
        assert_eq!(eval_ok("(if true 1)"), Value::int(1));
        assert_eq!(eval_ok("(if false 1)"), Value::NIL);
        assert_eq!(eval_repr("(let [x 5] (if true x))"), "5");
    }

    #[test]
    fn variadic_parameters_pack_rest() {
        assert_eq!(eval_repr("((fn [a & rest] rest) 1 2 3)"), "(2 3)");
        assert_eq!(eval_ok("((fn [a & rest] rest) 1)"), Value::NIL);
        assert_eq!(eval_repr("((fn [& rest] rest) 1 2)"), "(1 2)");
        assert_eq!(eval("((fn [a b] (+ a b)) 1)").unwrap_err().kind(), "arity");
        // `&opt` parameters bind defaults and honour the arity range.
        assert_eq!(eval_repr("((fn [a &opt (b 9)] b) 1)"), "9");
        assert_eq!(eval_repr("((fn [a &opt (b 9)] b) 1 2)"), "2");
        assert_eq!(
            eval("((fn [a &opt (b 9)] b) 1 2 3)").unwrap_err().kind(),
            "arity"
        );
    }

    #[test]
    fn quasiquote_lists_and_splicing() {
        assert_eq!(eval_repr("(let [x 5] `(a ,x))"), "(a 5)");
        assert_eq!(eval_repr("`(a ,@(quote (1 2)) b)"), "(a 1 2 b)");
        assert_eq!(eval_repr("`(a b)"), "(a b)");
        assert_eq!(eval_repr("`(a . b)"), "(a . b)");
        assert_eq!(eval_repr("`(a ,@nil b)"), "(a b)");
    }

    #[test]
    fn quasiquote_vectors_and_maps() {
        assert_eq!(eval_repr("`[a ,(+ 1 2) ,@(quote (3 4))]"), "[a 3 3 4]");
        assert_eq!(eval_repr("`{:a ,(+ 1 1)}"), "{:a 2}");
    }

    #[test]
    fn splicing_and_materialisation_accept_any_iterable() {
        // `,@` drains any built-in iterable, not just sequences.
        assert_eq!(eval_repr("`(1 ,@\"ab\")"), "(1 #\\a #\\b)");
        assert_eq!(eval_repr("`(1 ,@(buffer 1 2))"), "(1 1 2)");
        assert_eq!(eval_repr("`(1 ,@(slice @[1 2 3] 0 2))"), "(1 1 2)");
        assert_eq!(eval_repr("`(1 ,@{:a 1})"), "(1 [:a 1])");
        assert_eq!(eval_repr("`(1 ,@@{:a 1})"), "(1 [:a 1])");

        // The same elements back `reverse` and the Vector/Tuple conversions.
        assert_eq!(eval_repr("(reverse \"ab\")"), "(#\\b #\\a)");
        assert_eq!(eval_repr("(reverse @{:a 1})"), "([:a 1])");
        assert_eq!(eval_repr("(Vector \"ab\")"), "@[#\\a #\\b]");
        assert_eq!(eval_repr("(Tuple \"ab\")"), "[#\\a #\\b]");

        // Non-iterables keep their operation-specific error kinds.
        assert_eq!(eval("`(1 ,@5)").unwrap_err().kind(), "type");
        assert_eq!(eval("(reverse 5)").unwrap_err().kind(), "reverse");
        assert_eq!(eval("(Vector 5)").unwrap_err().kind(), "type");
        // Improper lists are still rejected by `iter` with its own message.
        assert_eq!(eval("(iter (cons 1 2))").unwrap_err().kind(), "iter");
    }

    #[test]
    fn nested_quasiquote_preserves_inner_unquote() {
        assert_eq!(
            eval_repr("`(a `(b ,(c 1)))"),
            "(a (quasiquote (b (unquote (c 1)))))"
        );
    }

    #[test]
    fn defmacro_defines_compile_time_binding() {
        assert_eq!(
            eval_ok("(do (defmacro m [x] `(+ ,x 1)) (m 3))"),
            Value::int(4)
        );
    }

    #[test]
    fn macros_expand_recursively() {
        let source = "(do (defmacro m [x] `(+ ,x 1)) (defmacro w [x] `(m (* ,x 2))) (w 3))";
        assert_eq!(eval_ok(source), Value::int(7));
    }

    #[test]
    fn macros_emit_let_fn_and_if() {
        assert_eq!(
            eval_ok("(do (defmacro twice [e] `(let [t ,e] (+ t t))) (twice 21))"),
            Value::int(42)
        );
        assert_eq!(
            eval_ok("(do (defmacro my-when [c & body] `(if ,c (do ,@body))) (my-when true 1 2 3))"),
            Value::int(3)
        );
        assert_eq!(
            eval_ok("(do (defmacro adder [n] `(fn [x] (+ x ,n))) ((adder 5) 10))"),
            Value::int(15)
        );
    }

    #[test]
    fn self_expanding_macro_is_reported() {
        let err = eval("(do (defmacro loopy [x] `(loopy ,x)) (loopy 1))")
            .expect_err("expected a macro recursion error");
        assert_eq!(err.kind(), "syntax");
    }

    #[test]
    fn macro_cannot_capture_locals() {
        let err =
            eval("(let [x 1] (defmacro m [] x))").expect_err("expected a macro capture error");
        assert_eq!(err.kind(), "syntax");
    }

    #[test]
    fn gensym_is_unique_and_with_gensyms_binds() {
        assert_eq!(eval_ok("(= (gensym) (gensym))"), Value::bool(false));
        assert!(eval_repr("(gensym 'foo)").starts_with("foo__"));
        assert_eq!(
            eval_ok("(do (defmacro m [] (with-gensyms [t] `(let [,t 5] ,t))) (m))"),
            Value::int(5)
        );
        assert_eq!(
            eval_ok("(do (defmacro m [e] (with-gensyms [t] `(let [,t ,e] (+ ,t ,t)))) (m 21))"),
            Value::int(42)
        );
    }

    #[test]
    fn macroexpand_1_and_macroexpand() {
        let one = "(do (defmacro m [x] `(+ ,x 1)) (defmacro w [x] `(m (* ,x 2))) \
                   (macroexpand-1 '(w 3)))";
        assert_eq!(eval_repr(one), "(m (* 3 2))");
        let full = "(do (defmacro m [x] `(+ ,x 1)) (defmacro w [x] `(m (* ,x 2))) \
                    (macroexpand '(w 3)))";
        assert_eq!(eval_repr(full), "(+ (* 3 2) 1)");
        assert_eq!(eval_repr("(macroexpand '(+ 1 2))"), "(+ 1 2)");
        assert_eq!(eval_repr("(macroexpand-1 '(+ 1 2))"), "(+ 1 2)");
    }

    #[test]
    fn defn_and_defn_minus_are_macros() {
        assert_eq!(eval_ok("(do (defn f [x] (+ x 1)) (f 4))"), Value::int(5));
        assert_eq!(eval_ok("(do (defn- g [x] x) (g 9))"), Value::int(9));
        assert_eq!(
            eval_repr("(do (defn h [a & rest] rest) (h 1 2 3))"),
            "(2 3)"
        );
    }

    #[test]
    fn symbol_qualification_helpers() {
        assert_eq!(eval_repr("(qualify-symbol 'gensym)"), "langsam.core/gensym");
        assert_ne!(eval_ok("(resolve 'gensym)"), Value::NIL);
        assert_eq!(eval_ok("(resolve 'definitely-not-bound)"), Value::NIL);
        // `deref` reads the root value of a resolved Var.
        assert_eq!(
            eval_repr("(do (def resolved-var 41) (deref (resolve 'resolved-var)))"),
            "41"
        );
        assert_eq!(eval_repr("((deref (resolve 'car)) '(1 2))"), "1");
        // A Var holding `nil` derefs to `nil`; an unresolved name derefs to nil's
        // own `deref` error because `resolve` returned nil.
        assert_eq!(
            eval_repr("(do (def nil-var nil) (deref (resolve 'nil-var)))"),
            "nil"
        );
        assert_eq!(
            eval("(deref (resolve 'definitely-not-bound))")
                .unwrap_err()
                .kind(),
            "deref"
        );
        // Wrong arity is an `arity` error; a non-symbol is a `type` error.
        assert_eq!(eval("(resolve)").unwrap_err().kind(), "arity");
        assert_eq!(eval("(resolve 'a 'b)").unwrap_err().kind(), "arity");
        assert_eq!(eval("(resolve \"x\")").unwrap_err().kind(), "type");
        assert_eq!(eval("(qualify-symbol)").unwrap_err().kind(), "arity");
        assert_eq!(eval("(qualify-symbol 'a 'b)").unwrap_err().kind(), "arity");
        assert_eq!(eval("(qualify-symbol 1)").unwrap_err().kind(), "type");
    }

    // ------------------------------------------------------------------
    // P8 tests: collections, mutation, iteration
    // ------------------------------------------------------------------

    #[test]
    fn vector_get_and_put() {
        assert_eq!(eval_ok("(get [10 20 30] 1)"), Value::int(20));
        assert_eq!(eval_ok("(get [10 20 30] -1)"), Value::int(30));
        assert_eq!(
            eval_repr("(let [v @[1 2 3]] (do (put! v 0 9) v))"),
            "@[9 2 3]"
        );
        assert_eq!(eval("(get [1 2] 5)").unwrap_err().kind(), "get");
    }

    #[test]
    fn map_get_put_del_and_presence() {
        assert_eq!(eval_ok("(get {:a 1} :a)"), Value::int(1));
        assert_eq!(eval_ok("(get {:a 1} :b)"), Value::NIL);
        assert_eq!(eval_ok("(contains? {:a nil} :a)"), Value::bool(true));
        assert_eq!(eval_ok("(contains? {:a nil} :b)"), Value::bool(false));
        assert_eq!(
            eval_repr("(let [m @{:a 1}] (do (put! m :b 2) m))"),
            "@{:a 1 :b 2}"
        );
        assert_eq!(
            eval_repr("(let [m @{:a 1 :b 2}] (do (del! m :a) m))"),
            "@{:b 2}"
        );
        assert_eq!(eval_ok("(let [m @{:a 1 :b 2}] (del! m :a))"), Value::int(1));
    }

    #[test]
    fn mutable_map_keys_are_rejected() {
        assert_eq!(
            eval("(let [m @{}] (put! m @[1] :x))").unwrap_err().kind(),
            "hash"
        );
        assert_eq!(eval("{@[1] :x}").unwrap_err().kind(), "hash");
    }

    #[test]
    fn slices_share_backing_storage() {
        assert_eq!(
            eval_ok("(let [s (slice [1 2 3 4] 1 3)] (get s 0))"),
            Value::int(2)
        );
        assert_eq!(
            eval_ok("(let [s (slice [1 2 3 4] 1 3)] (get s -1))"),
            Value::int(3)
        );
        assert_eq!(
            eval_ok("(let [v @[10 20 30 40] s (slice v 1 3)] (do (put! s 0 99) (get v 1)))"),
            Value::int(99)
        );
        assert_eq!(
            eval_ok("(let [v @[10 20 30 40] s (slice v 1 3)] (do (put! v 2 77) (get s 1)))"),
            Value::int(77)
        );
        assert_eq!(
            eval_repr(
                "(let [v @[1 2 3 4 5] s1 (slice v 1 5) s2 (slice s1 1 3)] (do (put! s2 0 30) v))"
            ),
            "@[1 2 30 4 5]"
        );
    }

    #[test]
    fn copy_is_shallow_deepcopy_is_deep() {
        let shallow =
            "(let [m @{:a @{:b 1}} c (copy m)] (do (put! (get m :a) :b 2) (get (get c :a) :b)))";
        assert_eq!(eval_ok(shallow), Value::int(2));
        let deep =
            "(let [m @{:a @{:b 1}} c (deepcopy m)] (do (put! (get m :a) :b 2) (get (get c :a) :b)))";
        assert_eq!(eval_ok(deep), Value::int(1));
    }

    #[test]
    fn deepcopy_rejects_cycles() {
        let err = eval("(let [v @[1]] (do (put! v 0 v) (deepcopy v)))").unwrap_err();
        assert_eq!(err.kind(), "copy");
    }

    #[test]
    fn gep_and_swap() {
        let source =
            "(let [m @{:a 1} r (gep m :a)] (do (swap-ref! r (fn [v] (+ v 10))) (get m :a)))";
        assert_eq!(eval_ok(source), Value::int(11));
        let source = "(let [m @{:a 1} r (gep m :a)] (do (inc-ref! r) (get m :a)))";
        assert_eq!(eval_ok(source), Value::int(2));
        assert_eq!(eval_ok("(let [m @{:a 1}] (gep m :b))"), Value::NIL);
        assert_eq!(eval_ok("(let [m @{:a 1} r (gep m :a)] @r)"), Value::int(1));
    }

    #[test]
    fn swap_family_separates_binding_and_reference() {
        // The `!` family rebinds a binding.
        assert_eq!(eval_ok("(let [n 5] (do (inc! n) n))"), Value::int(6));
        assert_eq!(eval_ok("(let [n 5] (do (dec! n) n))"), Value::int(4));
        assert_eq!(eval_ok("(let [n 5] (do (swap! n + 3) n))"), Value::int(8));
        // The `-ref!` family writes through a `Reference`.
        assert_eq!(
            eval_ok("(let [m @{:a 1} r (gep m :a)] (do (inc-ref! r) (:a m)))"),
            Value::int(2)
        );
        assert_eq!(
            eval_ok("(let [m @{:a 1} r (gep m :a)] (do (swap-ref! r + 8) (:a m)))"),
            Value::int(9)
        );
        assert_eq!(
            eval_ok("(let [m @{:a 1} r (gep m :a)] (do (dec-ref! r) (:a m)))"),
            Value::int(0)
        );
        assert_eq!(
            eval_ok("(let [m @{:a 1}] (do (inc-ref! (gep m :a)) (:a m)))"),
            Value::int(2)
        );
        // No automatic fallback: a non-symbol target is a `syntax` error.
        assert_eq!(
            eval("(let [m @{:a 1}] (inc! (gep m :a)))")
                .unwrap_err()
                .kind(),
            "syntax"
        );
        assert_eq!(
            eval("(let [m @{:a 1}] (dec! (gep m :a)))")
                .unwrap_err()
                .kind(),
            "syntax"
        );
        assert_eq!(
            eval("(let [m @{:a 1}] (swap! (gep m :a) + 1))")
                .unwrap_err()
                .kind(),
            "syntax"
        );
        assert_eq!(
            eval("(let [m @{:a 1}] (set! (gep m :a) 1))")
                .unwrap_err()
                .kind(),
            "syntax"
        );
        // `inc!` on a symbol holding a `Reference` rebinds the symbol (and `+`
        // has no implementation for a `Reference`) instead of mutating through.
        assert_eq!(
            eval("(let [r (gep @{:a 1} :a)] (inc! r))")
                .unwrap_err()
                .kind(),
            "protocol"
        );
        // `set-ref!` requires a `Reference`.
        assert_eq!(eval("(set-ref! 5 1)").unwrap_err().kind(), "set-ref");
    }

    #[test]
    fn set_bang_on_bindings() {
        assert_eq!(eval_ok("(let [x 1] (do (set! x 5) x))"), Value::int(5));
        assert_eq!(
            eval_ok("(do (def p8-var 1) (set! p8-var 5) p8-var)"),
            Value::int(5)
        );
    }

    #[test]
    fn iteration_sequences() {
        assert_eq!(eval_ok("(let [it (iter [10 20 30])] @it)"), Value::int(10));
        assert_eq!(
            eval_ok("(let [it (iter [10 20 30])] (do (next it) @it))"),
            Value::int(20)
        );
        assert_eq!(eval_repr("(let [it (iter {:a 1})] @it)"), "[:a 1]");
        assert_eq!(eval_ok("(let [it (iter \"ab\")] @it)"), Value::char('a'));
        assert_eq!(eval_ok("(let [it (iter (buffer 1 2))] @it)"), Value::int(1));
        assert_eq!(eval_ok("(iter nil)"), Value::NIL);
    }

    #[test]
    fn iterator_exhaustion_raises() {
        assert_eq!(
            eval("(let [it (iter [1])] (do (next it) @it))")
                .unwrap_err()
                .kind(),
            "deref"
        );
        assert_eq!(
            eval("(let [it (iter [1])] (do (next it) (next it)))")
                .unwrap_err()
                .kind(),
            "next"
        );
    }

    #[test]
    fn invokable_collections() {
        assert_eq!(eval_ok("({:a 1} :a)"), Value::int(1));
        assert_eq!(eval_ok("([10 20] 1)"), Value::int(20));
        assert_eq!(eval_ok("(:a {:a 1})"), Value::int(1));
    }

    #[test]
    fn apply_calls_functions() {
        assert_eq!(eval_ok("(apply + [1 2 3])"), Value::int(6));
        assert_eq!(eval_ok("(apply + (quote (1 2 3)))"), Value::int(6));
        assert_eq!(eval_ok("(apply (fn [a b] (- a b)) [10 4])"), Value::int(6));
    }

    #[test]
    fn structural_equality_for_collections() {
        assert_eq!(eval_ok("(= [1 2 3] [1 2 3])"), Value::bool(true));
        assert_eq!(eval_ok("(= [1 2] [1 3])"), Value::bool(false));
        assert_eq!(eval_ok("(= {:a 1 :b 2} {:b 2 :a 1})"), Value::bool(true));
        assert_eq!(
            eval_ok("(= (quote (1 2)) (quote (1 2)))"),
            Value::bool(true)
        );
        assert_eq!(eval_ok("(= (buffer 1 2) (buffer 1 2))"), Value::bool(true));
    }

    #[test]
    fn equality_detects_cycles() {
        let source = "(let [a @[1] b @[1]] (do (put! a 0 a) (put! b 0 b) (= a b)))";
        assert_eq!(eval(source).unwrap_err().kind(), "cycle");
        assert_eq!(
            eval_ok("(let [v @[1]] (do (put! v 0 v) (= v v)))"),
            Value::bool(true)
        );
    }

    #[test]
    fn len_and_str_helpers() {
        assert_eq!(eval_ok("(len [1 2 3])"), Value::int(3));
        assert_eq!(eval_ok("(len {:a 1 :b 2})"), Value::int(2));
        assert_eq!(eval_ok("(len \"h\u{e9}llo\")"), Value::int(5));
        assert_eq!(eval_repr("(str \"a\" :b 3)"), "\"a:b3\"");
        assert_eq!(
            eval_repr("(format \"x=%s y=%r\" 1 [2 3])"),
            "\"x=1 y=[2 3]\""
        );
    }

    // ------------------------------------------------------------------
    // P9 tests: protocols and dispatch
    // ------------------------------------------------------------------

    #[test]
    fn user_protocol_extends_existing_types() {
        let source = "(do (defprotocol Greet (greet [x])) \
                      (extend-type Int Greet (greet [x] \"int\")) \
                      (extend-type Vector Greet (greet [x] \"vec\")) \
                      (str (greet 1) (greet @[1])))";
        assert_eq!(eval_repr(source), "\"intvec\"");
    }

    #[test]
    fn protocol_default_implementation_runs() {
        assert_eq!(
            eval_repr("(do (defprotocol P (m [x] :default)) (m 5))"),
            ":default"
        );
        let source = "(do (defprotocol P (m [x] :default)) \
                      (extend-type Int P (m [x] :override)) (m 5))";
        assert_eq!(eval_repr(source), ":override");
    }

    #[test]
    fn protocol_redefinition_invalidates_cache() {
        let source = "(do (defprotocol P (m [x])) \
                      (extend-type Int P (m [x] 1)) \
                      (def before (m 5)) \
                      (extend-type Int P (m [x] 2)) \
                      (list before (m 5)))";
        assert_eq!(eval_repr(source), "(1 2)");
    }

    #[test]
    fn missing_protocol_implementation_raises() {
        assert_eq!(
            eval("(do (defprotocol P (m [x])) (m 5))")
                .unwrap_err()
                .kind(),
            "protocol"
        );
    }

    #[test]
    fn builtin_types_are_closed_to_operation_overrides() {
        // The built-in fast path wins for built-in types, so these extensions
        // are inert (this is the documented, intended behavior).
        assert_eq!(
            eval("(do (extend-type Int Indexable (get [self k] :custom)) (get 5 :x))")
                .unwrap_err()
                .kind(),
            "get"
        );
        assert_eq!(
            eval_repr("(do (extend-type Int Equatable (equal [self other] true)) (= 1 2))"),
            "false"
        );
        assert_eq!(
            eval_repr("(do (extend-type Int Arithmetic (add [self other] :added)) (+ 1 2))"),
            "3"
        );
        assert_eq!(
            eval_repr("(do (extend-type Vector Sized (len [self] 999)) (len @[1 2 3]))"),
            "3"
        );
        assert_eq!(
            eval_repr("(do (extend-type Int Showable (repr [self] \"INT\")) (repr 5))"),
            "\"5\""
        );
    }

    #[test]
    fn user_types_dispatch_through_operation_protocols() {
        fn widget_get(_vm: &mut Vm, _args: &[Value]) -> Result<Value> {
            Ok(Value::int(42))
        }

        let mut vm = Vm::new();
        let ty = vm.alloc_type("Widget", 1_000, None, Vec::new(), false);
        let Value::Ref(ty_id) = ty else {
            unreachable!()
        };
        let record = Value::object(vm.alloc_object(Object::Record {
            descriptor: ty_id,
            fields: Vec::new(),
        }));
        let protocol = vm.builtin_protocol("Indexable").unwrap();
        let implementation = vm.alloc_native("widget-get", widget_get);
        vm.register_extension(protocol, ty_id, "get", implementation);
        assert_eq!(
            native_get(&mut vm, &[record, Value::int(0)]).unwrap(),
            Value::int(42)
        );
        // A built-in value still uses the fast path.
        let vector = vm.alloc_vector(vec![Value::int(1)]);
        assert_eq!(
            native_get(&mut vm, &[vector, Value::int(0)]).unwrap(),
            Value::int(1)
        );
    }

    #[test]
    fn type_and_isa_predicates() {
        assert_eq!(eval_ok("(isa? [1] Tuple)"), Value::bool(true));
        assert_eq!(eval_ok("(isa? @[1] Vector)"), Value::bool(true));
        assert_eq!(eval_ok("(isa? 5 Int)"), Value::bool(true));
        assert_eq!(eval_ok("(isa? 5 Float)"), Value::bool(false));
        assert_eq!(eval_ok("(type? (type 5))"), Value::bool(true));
        assert_eq!(eval_ok("(protocol? (type 5))"), Value::bool(false));
    }

    // ------------------------------------------------------------------
    // P11 tests: full pattern language
    // ------------------------------------------------------------------

    #[test]
    fn map_patterns_and_presence() {
        assert_eq!(
            eval_repr("(let [{a :a b :b} {:a 1 :b 2 :c 3}] (list a b))"),
            "(1 2)"
        );
        assert_eq!(
            eval_repr("(let [{:keys [a c]} {:a 1 :b 2 :c 3}] (list a c))"),
            "(1 3)"
        );
        // Missing key uses the default; a present `nil` does not.
        assert_eq!(eval_repr("(let [{:keys [(a 2)]} {}] a)"), "2");
        assert_eq!(eval_repr("(let [{:keys [(a 2)]} {:a nil}] a)"), "nil");
        // Non-map associatives fall back to `get`.
        assert_eq!(eval_repr("(let [{x 0} [10 20]] x)"), "10");
        // A non-associative rhs is a bind failure.
        assert_eq!(eval("(let [{a :a} 5] a)").unwrap_err().kind(), "bind");
    }

    #[test]
    fn cons_and_logic_patterns() {
        assert_eq!(
            eval_repr("(let [(cons a b) (cons :x :y)] (list a b))"),
            "(:x :y)"
        );
        assert_eq!(
            eval_repr("(let [(cons a b c) (list :x :y :z)] (list a b c))"),
            "(:x :y (:z))"
        );
        assert_eq!(
            eval_repr("(let [(and (pred (fn [x] (= x 5))) f) 5] f)"),
            "5"
        );
        assert_eq!(eval_repr("(let [(or (Int s) (Tuple s)) [:a]] s)"), "[:a]");
        assert_eq!(eval_repr("(let [(or (Int s) (Tuple s)) 5] s)"), "5");
        assert_eq!(
            eval("(let [(or (Int s) (Tuple s)) \"x\"] s)")
                .unwrap_err()
                .kind(),
            "bind"
        );
        assert_eq!(eval_repr("(let [(and v (guard (> v 3))) 4] v)"), "4");
        assert_eq!(
            eval("(let [(and v (guard (> v 3))) 2] v)")
                .unwrap_err()
                .kind(),
            "bind"
        );
    }

    #[test]
    fn quasiquoted_patterns() {
        assert_eq!(eval_repr("(let [`(a b ,x d) '(a b foo d)] x)"), "foo");
        assert_eq!(
            eval_repr("(let [`(a b ,@rest) '(a b 1 2 3)] rest)"),
            "(1 2 3)"
        );
        assert_eq!(eval_repr("(let [`(a ,x) '(a 1)] x)"), "1");
    }

    #[test]
    fn optional_parameters_bind_defaults_and_rest() {
        let source = "(let [f (fn [x y &opt (z (+ x y)) & rest] (list x y z rest))] \
                      (list (f 1 2) (f 1 2 3) (f 1 2 3 4 5)))";
        assert_eq!(eval_repr(source), "((1 2 3 nil) (1 2 3 nil) (1 2 3 (4 5)))");
    }

    #[test]
    fn invalid_sequence_patterns_are_syntax_errors() {
        for source in [
            "(let [[&] v] v)",
            "(let [[& a b] v] v)",
            "(let [[&opt] v] v)",
            "(let [[&opt (x 1 y z)] v] v)",
        ] {
            assert_eq!(eval(source).unwrap_err().kind(), "syntax", "{source}");
        }
    }

    #[test]
    fn if_match_falls_back_but_if_let_does_not() {
        assert_eq!(eval_repr("(if-match [(Int y) 5] y :none)"), "5");
        assert_eq!(eval_repr("(if-match [(Int y) \"x\"] y :none)"), ":none");
        assert_eq!(eval_repr("(if-let [y 5] y :none)"), "5");
        assert_eq!(eval_repr("(if-let [y nil] y :none)"), ":none");
        // A binding error in `if-let` propagates (not treated as no-match).
        assert_eq!(
            eval("(if-let [[a b] [1]] a :none)").unwrap_err().kind(),
            "bind"
        );
    }

    #[test]
    fn stdlib_binding_wrappers() {
        assert_eq!(eval_repr("(when-let [x 5] x)"), "5");
        assert_eq!(eval_repr("(when-let [x nil] x)"), "nil");
        assert_eq!(eval_repr("(when-match [[a b] [1 2]] (+ a b))"), "3");
        assert_eq!(eval_repr("(cond-let [x 5] x :none)"), "5");
        assert_eq!(eval_repr("(cond-let [x nil] :a [y 6] y :none)"), "6");
        assert_eq!(eval_repr("(cond-match [[a b] [1 2]] (+ a b) :none)"), "3");
    }

    #[test]
    fn def_accepts_patterns() {
        assert_eq!(eval_repr("(do (def [a b] [1 2]) (list a b))"), "(1 2)");
    }

    // ------------------------------------------------------------------
    // P12 tests: exceptions, finally, eval
    // ------------------------------------------------------------------

    #[test]
    fn throw_and_catch_bind_the_payload() {
        assert_eq!(eval_repr("(try (throw 'boom) (catch e e))"), "boom");
        assert_eq!(eval_repr("(try (throw 5) (catch e e))"), "5");
        assert_eq!(
            eval_repr("(try (throw '(oops . \"boom\")) (catch (cons k m) (list k m)))"),
            "(oops \"boom\")"
        );
    }

    #[test]
    fn multiple_catch_clauses_try_patterns_in_order() {
        assert_eq!(
            eval_repr("(try (throw 5) (catch (Int n) (list :int n)) (catch e :other))"),
            "(:int 5)"
        );
        assert_eq!(
            eval_repr("(try (throw 's) (catch (Int n) :int) (catch (Symbol s) (list :sym s)))"),
            "(:sym s)"
        );
    }

    #[test]
    fn unmatched_exception_propagates() {
        let err = eval("(try (throw 'x) (catch (Int n) n))").unwrap_err();
        assert_eq!(err.kind(), "throw");
    }

    #[test]
    fn rust_errors_become_catchable_exceptions() {
        assert_eq!(eval_repr("(try (get 5 0) (catch e (ex-kind e)))"), "get");
        assert_eq!(
            eval_repr("(try (get 5 0) (catch e (ex-message e)))"),
            "\"cannot index a Int\""
        );
    }

    #[test]
    fn finally_runs_on_normal_and_throw() {
        assert_eq!(
            eval_repr("(let [x :before] (try 42 (finally (set! x :ran))) x)"),
            ":ran"
        );
        let nested = "(let [log \"\"] \
                        (do (try \
                              (try (throw 'x) (finally (set! log (str log \"a\")))) \
                              (catch e (set! log (str log \"b\"))) \
                              (finally (set! log (str log \"c\")))) \
                            log))";
        assert_eq!(eval_repr(nested), "\"abc\"");
    }

    #[test]
    fn finally_runs_on_return() {
        assert_eq!(eval_repr("((fn [] (try (return 1) (finally :f))))"), "1");
        assert_eq!(
            eval_repr("((fn [] (try (return 1) (finally (return 2)))))"),
            "2"
        );
        assert_eq!(
            eval_repr("((fn [] (try (throw 'x) (catch e (return :caught)) (finally nil))))"),
            ":caught"
        );
        assert_eq!(
            eval_repr("((fn [] (try (try (return 1) (finally :f1)) (finally :f2))))"),
            "1"
        );
    }

    #[test]
    fn finally_can_override_with_throw() {
        let err = eval("((fn [] (try (return 1) (finally (throw 'override)))))").unwrap_err();
        assert_eq!(err.kind(), "throw");
    }

    #[test]
    fn unwinding_closes_upvalues() {
        let source = "(do (def saved nil) \
                        (try ((fn [] (let [x 42] (set! saved (fn [] x)) (throw 'boom)))) \
                             (catch e nil)) \
                        (saved))";
        assert_eq!(eval_repr(source), "42");
    }

    #[test]
    fn unwinding_restores_stack_depth() {
        let mut vm = Vm::new();
        let before = vm.stack_depth();
        vm.eval_str("(try (throw 'x) (catch e e))").expect("catch");
        assert_eq!(vm.stack_depth(), before);
        vm.eval_str("((fn [] (try (return 1) (finally nil))))")
            .expect("return");
        assert_eq!(vm.stack_depth(), before);
    }

    #[test]
    fn eval_uses_the_current_namespace_and_not_locals() {
        assert_eq!(eval_repr("(do (def a 1) (eval '(+ a 1)))"), "2");
        // Lexical locals are not visible to `eval`.
        assert_eq!(
            eval("(do (def f (fn [x] (eval 'x))) (f 5))")
                .unwrap_err()
                .kind(),
            "syntax"
        );
        // Explicit namespace form.
        assert_eq!(eval_repr("(do (ns other) (def z 9) (eval 'z 'other))"), "9");
    }

    #[test]
    fn eval_propagates_throws_to_the_caller() {
        assert_eq!(eval_repr("(try (eval '(throw 'deep)) (catch e e))"), "deep");
    }

    #[test]
    fn assert_raises_kind_assert() {
        assert_eq!(eval_repr("(do (assert (= 1 1)) :ok)"), ":ok");
        assert_eq!(
            eval_repr("(try (assert (= 1 2)) (catch e (list (ex-kind e) (ex-message e))))"),
            "(assert \"assertion failed: (= 1 2)\")"
        );
    }

    #[test]
    fn exceptions_are_first_class() {
        assert_eq!(eval_repr("(deref (Exception :payload))"), ":payload");
        assert_eq!(eval_repr("(type (Exception 1))"), "#<Type Exception>");
        assert_eq!(eval_repr("(try (throw (Exception :p)) (catch e e))"), ":p");
    }

    #[test]
    fn gc_is_available() {
        assert!(eval("(gc)").is_ok());
    }

    // ------------------------------------------------------------------
    // P2/P3 tests retained
    // ------------------------------------------------------------------

    #[test]
    fn roots_survive_collection_and_popped_roots_do_not() {
        let mut vm = Vm::new();
        vm.gc(); // settle the core library's load-time garbage
        let base = vm.live_objects();
        let keep = vm.alloc_string("keep");
        let drop = vm.alloc_string("drop");

        vm.push_root(keep);
        vm.push_root(drop);
        assert_eq!(vm.root_count(), 2);

        let stats = vm.gc();
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, base + 2);

        assert_eq!(vm.pop_root(), Some(drop));
        let stats = vm.gc();
        assert_eq!(stats.freed, 1, "the popped root should be reclaimed");
        assert_eq!(stats.live, base + 1);
        assert_eq!(vm.type_name(keep), "String");
    }

    #[test]
    fn interned_values_are_never_collected() {
        let mut vm = Vm::new();
        vm.gc(); // settle the core library's load-time garbage
        let base = vm.live_objects();
        vm.alloc_symbol("permanent");
        vm.alloc_keyword("permanent");
        let stats = vm.gc();
        assert_eq!(stats.freed, 0);
        assert_eq!(stats.live, base + 2);
    }

    #[test]
    fn type_names_for_immediates_and_objects() {
        let mut vm = Vm::new();
        assert_eq!(vm.type_name(Value::NIL), "Nil");
        assert_eq!(vm.type_name(Value::bool(true)), "Boolean");
        assert_eq!(vm.type_name(Value::int(1)), "Int");
        assert_eq!(vm.type_name(Value::uint(1)), "UInt");
        assert_eq!(vm.type_name(Value::float(1.0)), "Float");
        assert_eq!(vm.type_name(Value::char('a')), "Char");
        let s = vm.alloc_string("x");
        assert_eq!(vm.type_name(s), "String");
    }

    #[test]
    fn repr_of_readable_data() {
        let mut vm = Vm::new();
        assert_eq!(vm.repr(Value::NIL), "nil");
        assert_eq!(vm.repr(Value::bool(false)), "false");
        assert_eq!(vm.repr(Value::int(-3)), "-3");
        assert_eq!(vm.repr(Value::uint(3)), "3u");
        assert_eq!(vm.repr(Value::float(1.0)), "1.0");
        assert_eq!(vm.repr(Value::char('\n')), "#\\newline");
        let s = vm.alloc_string("a\n\"b\"");
        assert_eq!(vm.repr(s), "\"a\\n\\\"b\\\"\"");
        let sym = vm.alloc_symbol("foo");
        assert_eq!(vm.repr(sym), "foo");
        let kw = vm.alloc_keyword("bar");
        assert_eq!(vm.repr(kw), ":bar");

        let tail = vm.alloc_cons(Value::int(2), Value::NIL);
        let list = vm.alloc_cons(Value::int(1), tail);
        assert_eq!(vm.repr(list), "(1 2)");
        let dotted = vm.alloc_cons(Value::int(1), Value::int(2));
        assert_eq!(vm.repr(dotted), "(1 . 2)");
        let vec = vm.alloc_vector(vec![Value::int(1), Value::int(2)]);
        assert_eq!(vm.repr(vec), "@[1 2]");
        let tup = vm.alloc_tuple(vec![Value::int(1), Value::int(2)]);
        assert_eq!(vm.repr(tup), "[1 2]");
        let key = vm.alloc_keyword("a");
        let map = vm.alloc_map(vec![(key, Value::int(1))]);
        assert_eq!(vm.repr(map), "@{:a 1}");
        let struct_ = vm.alloc_struct(vec![(key, Value::int(1))]);
        assert_eq!(vm.repr(struct_), "{:a 1}");
    }

    #[test]
    fn refs_compare_by_identity() {
        let mut vm = Vm::new();
        let a = vm.alloc_string("x");
        let b = vm.alloc_string("x");
        assert_eq!(a, a, "the same handle is eq to itself");
        assert_ne!(a, b, "distinct heap objects are not eq");
        let sym = vm.alloc_symbol("s");
        let sym2 = vm.alloc_symbol("s");
        assert_eq!(sym, sym2, "interned symbols are the same object");
    }

    // ------------------------------------------------------------------
    // Namespaced symbols and keywords
    // ------------------------------------------------------------------

    #[test]
    fn symbol_and_keyword_accessors_expose_components() {
        assert_eq!(eval_repr("(symbol-name 'foo)"), "\"foo\"");
        assert_eq!(eval_repr("(symbol-namespace 'foo)"), "nil");
        assert_eq!(eval_repr("(symbol-name 'ns/foo)"), "\"foo\"");
        assert_eq!(eval_repr("(symbol-namespace 'ns/foo)"), "\"ns\"");
        assert_eq!(eval_repr("(keyword-name :ns/kw)"), "\"kw\"");
        assert_eq!(eval_repr("(keyword-namespace :ns/kw)"), "\"ns\"");
        assert_eq!(eval_repr("(keyword-namespace :key)"), "nil");
        // `/` and `ns//` are valid spellings.
        assert_eq!(eval_repr("(symbol-name '/)"), "\"/\"");
        assert_eq!(eval_repr("(symbol-namespace '/)"), "nil");
        assert_eq!(eval_repr("(symbol-name 'ns//)"), "\"/\"");
        assert_eq!(eval_repr("(symbol-namespace 'ns//)"), "\"ns\"");
        assert_eq!(eval_repr("(keyword-name :/)"), "\"/\"");
        assert_eq!(eval_repr("(keyword-namespace :ns//)"), "\"ns\"");
    }

    #[test]
    fn parts_accessors_return_immutable_tuples() {
        assert_eq!(eval_repr("(symbol-parts 'ns/foo)"), "[\"ns\" \"foo\"]");
        assert_eq!(eval_repr("(symbol-parts 'foo)"), "[nil \"foo\"]");
        assert_eq!(eval_repr("(keyword-parts :ns/kw)"), "[\"ns\" \"kw\"]");
        assert_eq!(eval_repr("(keyword-parts :kw)"), "[nil \"kw\"]");
        assert_eq!(eval_repr("(tuple? (symbol-parts 'foo))"), "true");
        assert_eq!(eval_repr("(tuple? (keyword-parts :foo))"), "true");
    }

    #[test]
    fn accessors_reject_other_types_and_wrong_arity() {
        assert_eq!(eval("(symbol-name :foo)").unwrap_err().kind(), "type");
        assert_eq!(eval("(keyword-name 'foo)").unwrap_err().kind(), "type");
        assert_eq!(
            eval("(symbol-namespace \"ns\")").unwrap_err().kind(),
            "type"
        );
        assert_eq!(eval("(keyword-parts 1)").unwrap_err().kind(), "type");
        assert_eq!(eval("(symbol-name)").unwrap_err().kind(), "arity");
        assert_eq!(
            eval("(keyword-namespace :a :b)").unwrap_err().kind(),
            "arity"
        );
        // The old generic accessors no longer exist.
        assert_eq!(eval_ok("(resolve 'name)"), Value::NIL);
        assert_eq!(eval_ok("(resolve 'namespace)"), Value::NIL);
    }

    #[test]
    fn symbols_and_keywords_intern_by_structured_pair() {
        assert_eq!(eval_repr("(eq 'ns/foo 'ns/foo)"), "true");
        assert_eq!(eval_repr("(eq 'foo 'ns/foo)"), "false");
        assert_eq!(eval_repr("(eq 'foo :foo)"), "false");
        assert_eq!(eval_repr("(eq :ns/kw :ns/kw)"), "true");
    }

    #[test]
    fn constructors_parse_and_preserve_components() {
        assert_eq!(eval_repr("(symbol \"ns/foo\")"), "ns/foo");
        assert_eq!(eval_repr("(symbol-name (symbol \"ns/foo\"))"), "\"foo\"");
        assert_eq!(eval_repr("(keyword \"ns/foo\")"), ":ns/foo");
        assert_eq!(eval_repr("(symbol 'ns/foo)"), "ns/foo");
        assert_eq!(eval_repr("(keyword :ns/foo)"), ":ns/foo");
        assert_eq!(eval_repr("(symbol \"/\")"), "/");
        assert_eq!(eval_repr("(keyword \"ns//\")"), ":ns//");
    }

    #[test]
    fn malformed_constructor_input_is_a_cast_error() {
        assert_eq!(eval("(symbol \"/foo\")").unwrap_err().kind(), "cast");
        assert_eq!(eval("(keyword \"a/b/c\")").unwrap_err().kind(), "cast");
    }

    #[test]
    fn accessor_results_are_ordinary_strings() {
        assert_eq!(eval_repr("(= (symbol-name 'foo) \"foo\")"), "true");
        assert_eq!(
            eval_repr("(eq (symbol-name 'foo) (symbol-name 'foo))"),
            "false"
        );
        assert_eq!(
            eval_repr("(eq (symbol-namespace 'ns/foo) (symbol-namespace 'ns/foo))"),
            "false"
        );
    }

    #[test]
    fn qualified_resolution_uses_structured_components() {
        // A fully-qualified namespace name resolves the local var there.
        assert_eq!(eval_repr("(langsam.core/car '(1 2))"), "1");
        // Quoted qualified symbols stay data and are never resolved.
        assert_eq!(eval_repr("'ns/foo"), "ns/foo");
    }

    #[test]
    fn accessors_distinguish_qualified_values() {
        let mut vm = Vm::new();
        let plain = vm.alloc_symbol("foo");
        let qualified = vm.alloc_symbol_parts(Some("ns"), "foo");
        let qualified_keyword = vm.alloc_keyword_parts(Some("ns"), "bar");
        let plain_keyword = vm.alloc_keyword("bar");

        // Parts accessors return the local component and written namespace.
        assert_eq!(vm.symbol_parts(plain), Some((None, "foo")));
        assert_eq!(vm.symbol_parts(qualified), Some((Some("ns"), "foo")));
        assert_eq!(
            vm.keyword_parts(qualified_keyword),
            Some((Some("ns"), "bar"))
        );
        assert_eq!(vm.keyword_parts(plain_keyword), Some((None, "bar")));

        // Accessors are kind-specific.
        assert_eq!(vm.symbol_parts(qualified_keyword), None);
        assert_eq!(vm.keyword_parts(qualified), None);

        // The unqualified accessors reject qualified values.
        assert_eq!(vm.unqualified_symbol_name(plain), Some("foo"));
        assert_eq!(vm.unqualified_symbol_name(qualified), None);
        assert_eq!(vm.unqualified_keyword_name(plain_keyword), Some("bar"));
        assert_eq!(vm.unqualified_keyword_name(qualified_keyword), None);
    }

    // ------------------------------------------------------------------
    // P17 tests: dynamic hash-backed maps
    // ------------------------------------------------------------------

    fn map_is_promoted(vm: &Vm, value: Value) -> bool {
        match value {
            Value::Ref(id) => match vm.heap.get(id) {
                Object::Map(map) => map.is_promoted(),
                _ => false,
            },
            _ => false,
        }
    }

    fn map_tombstones(vm: &Vm, value: Value) -> usize {
        match value {
            Value::Ref(id) => match vm.heap.get(id) {
                Object::Map(map) => map.tombstones(),
                _ => 0,
            },
            _ => 0,
        }
    }

    fn evaluate(source: &str) -> (Vm, Value) {
        let mut vm = Vm::new();
        let value = vm
            .eval_str(source)
            .unwrap_or_else(|err| panic!("failed to evaluate {source:?}: {err}"));
        (vm, value)
    }

    /// A Langsam expression building a map with distinct integer keys `0..n`.
    fn build_map_source(n: usize) -> String {
        format!("(let [m @{{}}] (each (fn [i] (put! m i i)) (range {n})) m)")
    }

    #[test]
    fn promotion_threshold_is_32_distinct_keys() {
        let (vm, m) = evaluate(&build_map_source(31));
        assert!(!map_is_promoted(&vm, m), "31 entries stay compact");
        assert_eq!(vm.value_len(m).unwrap(), 31);

        let (vm, m) = evaluate(&build_map_source(32));
        assert!(!map_is_promoted(&vm, m), "32 entries stay compact");
        assert_eq!(vm.value_len(m).unwrap(), 32);

        let (vm, m) = evaluate(&build_map_source(33));
        assert!(map_is_promoted(&vm, m), "the 33rd distinct key promotes");
        assert_eq!(vm.value_len(m).unwrap(), 33);
        assert_eq!(map_tombstones(&vm, m), 0);
    }

    #[test]
    fn updating_an_existing_key_does_not_promote() {
        let source = "(let [m @{}] (each (fn [i] (put! m i i)) (range 32)) (put! m 0 :updated) m)";
        let (mut vm, m) = evaluate(source);
        assert!(!map_is_promoted(&vm, m));
        let updated = vm.alloc_keyword("updated");
        assert_eq!(
            vm.map_get_value(m.as_ref_id().unwrap(), Value::int(0))
                .unwrap(),
            Some(updated)
        );
    }

    #[test]
    fn promoted_lookup_update_delete_and_reinsert() {
        let source = "(let [m @{}] (each (fn [i] (put! m i i)) (range 40)) \
                      (put! m 7 :seven) (del! m 3) (del! m 39) \
                      (put! m 3 :reinserted) \
                      (list (get m 7) (get m 3) (contains? m 3) (contains? m 39) (len m)))";
        assert_eq!(eval_repr(source), "(:seven :reinserted true false 39)");
    }

    #[test]
    fn insertion_order_survives_promotion_and_deletion() {
        let mut vm = Vm::new();
        let m = vm
            .eval_str(
                "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) \
                 (del! m 0) (del! m 34) (put! m 0 :first) m)",
            )
            .unwrap();
        assert!(map_is_promoted(&vm, m));
        let entries = vm.map_entries(m.as_ref_id().unwrap()).unwrap();
        let keys: Vec<i64> = entries
            .iter()
            .map(|(key, _)| match key {
                Value::Int(i) => *i,
                other => panic!("unexpected key {other:?}"),
            })
            .collect();
        let expected: Vec<i64> = (1..=33).chain(std::iter::once(0)).collect();
        assert_eq!(keys, expected, "delete then reinsert appends the key");
        assert_eq!(map_tombstones(&vm, m), 2);
    }

    #[test]
    fn map_equality_is_order_independent_across_representations() {
        assert_eq!(eval_ok("(= {:a 1 :b 2} {:b 2 :a 1})"), Value::bool(true));
        let source = "(= (let [m @{}] (each (fn [i] (put! m i i)) (range 40)) m) \
                       (let [m @{}] (each (fn [i] (put! m (- 39 i) (- 39 i))) (range 40)) m))";
        assert_eq!(eval_ok(source), Value::bool(true));
    }

    #[test]
    fn forced_hash_collision_is_resolved_by_equality() {
        let mut vm = Vm::new();
        let mut promoted = PromotedMap {
            entries: Vec::new(),
            index: HashMap::new(),
            live: 0,
        };
        promoted.insert_new(7, Value::int(1), Value::int(10));
        promoted.insert_new(7, Value::int(2), Value::int(20));
        assert_eq!(
            vm.find_in_promoted(&promoted, 7, Value::int(1)).unwrap(),
            Some(0)
        );
        assert_eq!(
            vm.find_in_promoted(&promoted, 7, Value::int(2)).unwrap(),
            Some(1)
        );
        assert_eq!(
            vm.find_in_promoted(&promoted, 7, Value::int(3)).unwrap(),
            None
        );
    }

    #[test]
    fn every_supported_key_category_looks_up() {
        let source = "(list \
            (get {1 :one} 1) \
            (get {1.5 :f} 1.5) \
            (get {#\\a :c} #\\a) \
            (get {true :t} true) \
            (get {nil :n} nil) \
            (get {\"s\" :s} (str \"s\")) \
            (get {'sym :sym} 'sym) \
            (get {:kw :kw} :kw) \
            (get {(list 1 2) :list} (list 1 2)) \
            (get {(list 1 (list 2 3)) :nested} (list 1 (list 2 3))))";
        assert_eq!(
            eval_repr(source),
            "(:one :f :c :t :n :s :sym :kw :list :nested)"
        );
    }

    #[test]
    fn promoted_map_hashes_list_keys() {
        let source = "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) \
                       (put! m (list 1 2) :list) \
                       (list (get m (list 1 2)) (get m 7) (contains? m (list 1 2)) (len m)))";
        assert_eq!(eval_repr(source), "(:list 7 true 36)");
    }

    #[test]
    fn mutable_values_are_rejected_recursively_in_list_keys() {
        assert_eq!(eval("{@[1] :x}").unwrap_err().kind(), "hash");
        assert_eq!(eval("{(list 1 @[2]) :x}").unwrap_err().kind(), "hash");
        assert_eq!(eval("{(list (list @[1])) :x}").unwrap_err().kind(), "hash");
        assert_eq!(eval("{(list 1 (buffer 2)) :x}").unwrap_err().kind(), "hash");
        assert_eq!(eval("{(list 1 @{:a 2}) :x}").unwrap_err().kind(), "hash");
        let promoted =
            "(let [m @{}] (each (fn [i] (put! m i i)) (range 33)) (put! m (list 1 @[2]) :x))";
        assert_eq!(eval(promoted).unwrap_err().kind(), "hash");
    }

    #[test]
    fn invalid_lookup_keys_are_absent_not_errors() {
        assert_eq!(eval_ok("(get {:a 1} [1])"), Value::NIL);
        assert_eq!(eval_ok("(contains? {:a 1} [1])"), Value::bool(false));
        assert_eq!(eval_ok("(del! (let [m @{:a 1}] m) [1])"), Value::NIL);
        let source = "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) \
                       (list (get m [1 2]) (contains? m {:a 1}) (del! m (buffer 1))))";
        assert_eq!(eval_repr(source), "(nil false nil)");
    }

    #[test]
    fn identity_based_keys_use_object_identity() {
        let source =
            "(let [f (fn [x] x) g (fn [x] x) m {f :f}] (list (get m f) (get m g) (contains? m f)))";
        assert_eq!(eval_repr(source), "(:f nil true)");
    }

    #[test]
    fn float_keys_canonicalize_nan_and_signed_zero() {
        let mut vm = Vm::new();
        let mut entries = vec![
            (Value::float(0.0), Value::int(1)),
            (Value::float(f64::NAN), Value::int(2)),
        ];
        for i in 0..INLINE_LIMIT {
            entries.push((Value::int(1000 + i as i64), Value::int(i as i64)));
        }
        let map = vm.alloc_map(entries);
        assert!(map_is_promoted(&vm, map));
        let id = map.as_ref_id().unwrap();
        assert_eq!(
            vm.map_get_value(id, Value::float(-0.0)).unwrap(),
            Some(Value::int(1))
        );
        assert_eq!(
            vm.map_get_value(id, Value::float(f64::NAN)).unwrap(),
            Some(Value::int(2))
        );
    }

    #[test]
    fn duplicate_keys_in_literals_keep_last_value_and_position() {
        assert_eq!(eval_repr("{:a 1 :b 2 :a 3}"), "{:a 3 :b 2}");
        assert_eq!(eval_ok("(len {:a 1 :b 2 :a 3})"), Value::int(2));
    }

    #[test]
    fn map_literals_and_put_follow_the_same_promotion_rule() {
        let literal = |n: usize| {
            let mut source = String::from("@{");
            for i in 0..n {
                source.push_str(&format!("{i} {i} "));
            }
            source.push('}');
            source
        };
        let (vm, m) = evaluate(&literal(32));
        assert!(!map_is_promoted(&vm, m));
        let (vm, m) = evaluate(&literal(33));
        assert!(map_is_promoted(&vm, m));
        assert_eq!(vm.value_len(m).unwrap(), 33);
    }

    #[test]
    fn promoted_iteration_keys_and_vals_skip_tombstones_in_order() {
        let mut vm = Vm::new();
        let m = vm
            .eval_str("(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) (del! m 10) m)")
            .unwrap();
        let entries = vm.map_entries(m.as_ref_id().unwrap()).unwrap();
        let keys: Vec<i64> = entries
            .iter()
            .map(|(key, _)| match key {
                Value::Int(i) => *i,
                other => panic!("unexpected key {other:?}"),
            })
            .collect();
        let expected: Vec<i64> = (0..35).filter(|i| *i != 10).collect();
        assert_eq!(keys, expected);

        let iterator = vm.make_iterator(m).unwrap();
        let first = vm.deref_value(iterator).unwrap();
        assert_eq!(vm.repr(first), "[0 0]");
    }

    #[test]
    fn gep_and_set_ref_work_on_promoted_maps() {
        let source = "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) \
                      (set-ref! (gep m 7) :seven) \
                      (list (get m 7) (gep m 100)))";
        assert_eq!(eval_repr(source), "(:seven nil)");
    }

    #[test]
    fn copies_are_rebuilt_from_live_entries() {
        let mut vm = Vm::new();
        let copy = vm
            .eval_str(
                "(let [m @{}] (each (fn [i] (put! m i i)) (range 35)) (del! m 0) (del! m 5) (copy m))",
            )
            .unwrap();
        assert_eq!(vm.value_len(copy).unwrap(), 33);
        assert_eq!(map_tombstones(&vm, copy), 0);

        let compact = vm
            .eval_str(
                "(let [m @{}] (each (fn [i] (put! m i i)) (range 33)) (del! m 0) (del! m 5) (deepcopy m))",
            )
            .unwrap();
        assert_eq!(vm.value_len(compact).unwrap(), 31);
        assert!(!map_is_promoted(&vm, compact));
        assert_eq!(map_tombstones(&vm, compact), 0);
    }

    #[test]
    fn gc_traces_promoted_maps() {
        let mut vm = Vm::new();
        let map = vm
            .eval_str("(let [m @{}] (each (fn [i] (put! m (str i) (list i))) (range 64)) m)")
            .unwrap();
        vm.push_root(map);
        vm.gc();
        assert_eq!(vm.value_len(map).unwrap(), 64);
        let key = vm.alloc_string("3");
        assert!(vm
            .map_get_value(map.as_ref_id().unwrap(), key)
            .unwrap()
            .is_some());
        vm.pop_root();
    }
}
