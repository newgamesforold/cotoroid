// SPDX-License-Identifier: GPL-3.0-or-later
//
// The type rules follow PyKotor's NSS compiler:
//   PyKotor `Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/classes.py`
//   (`CodeRoot`, `BinaryOperatorMapping`, `EngineCallExpression`, `FunctionDefinition`;
//   commit a1710587029c94d63d99897280b25eef4edee42f, LGPL-3.0-or-later;
//   Copyright the PyKotor contributors).
// Rewritten as a separate checking pass that produces a typed tree; operator tables,
// default-argument filling and the entry-point rule are ported, the rest is new.
//! Semantic analysis: names, types and constants, producing a typed tree for [`crate::codegen`].
//!
//! * Every expression gets a [`Ty`]; operators are resolved to their NCS opcode here
//!   (`ADDIF`, `MULVF`, `EQUALTT` ...), so code generation never re-derives types.
//! * Engine routines come from the `nwscript.nss` in force; their omitted arguments are filled
//!   from the prototype defaults. Engine constants are inlined as literals (`OBJECT_SELF` is
//!   `CONSTO 0`, `OBJECT_INVALID` is `CONSTO 1`, as the original compiler emits them).
//! * Script globals without `const` are variables (the original compiler allocates every one,
//!   used or not); `const` globals with a constant initialiser are inlined.
//! * Locals get a per-function [`VarId`]; parameters are `0..params.len()`.

use std::collections::BTreeMap;

use cotoroid_formats::ncs::Opcode;
use cotoroid_ncs::nss::{ConstValue, DefaultValue, NssFile, NssType};

use crate::ast::{self, AssignOp, BinOp, ExprKind, ForInit, IncDec, Item, StmtKind, Type, UnOp};
use crate::{CompileError, Pos};

/// Largest size of one value (struct) in bytes; NCS copy sizes are 16-bit.
const MAX_VALUE_SIZE: u32 = 0x8000;
/// Longest chain of engine constants referring to one another.
const MAX_CONST_CHAIN: usize = 64;

/// A resolved type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ty {
    Void,
    Int,
    Float,
    String,
    Object,
    Vector,
    Effect,
    Event,
    Location,
    Talent,
    Action,
    /// Index into [`Checked::structs`].
    Struct(usize),
}

/// A user struct.
#[derive(Debug, Clone, PartialEq)]
pub struct StructInfo {
    pub name: String,
    /// `(name, type, byte offset)` in declaration order.
    pub fields: Vec<(String, Ty, u32)>,
    pub size: u32,
}

/// A local variable slot of a function.
pub type VarId = u32;

/// Where a variable lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VarRef {
    /// A parameter or local of the current function.
    Local(VarId),
    /// A script global, by index into [`Checked::globals`].
    Global(u32),
}

/// A variable or a member of one: `size` bytes at `offset` inside the variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub var: VarRef,
    pub offset: u32,
    pub size: u32,
    /// Size of the whole variable.
    pub whole: u32,
}

/// A typed expression.
#[derive(Debug, Clone, PartialEq)]
pub struct TExpr {
    pub ty: Ty,
    pub kind: TExprKind,
}

/// One argument of an engine call.
#[derive(Debug, Clone, PartialEq)]
pub enum TArg {
    Value(TExpr),
    /// An `action` argument: compiled as a deferred block (`STORE_STATE`).
    Deferred(TExpr),
}

/// Typed expression kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum TExprKind {
    Int(i32),
    Float(f32),
    Str(Vec<u8>),
    Object(i32),
    /// `[x, y, z]`, three float expressions.
    Vector(Box<[TExpr; 3]>),
    Load(Place),
    /// A member of an rvalue struct or vector (`DESTRUCT`).
    Member {
        base: Box<TExpr>,
        offset: u32,
    },
    /// A user function; `args` already has its defaults.
    Call {
        func: usize,
        args: Vec<TExpr>,
    },
    /// An engine routine; `args` already has its defaults.
    Action {
        routine: u16,
        args: Vec<TArg>,
    },
    Unary {
        op: Opcode,
        operand: Box<TExpr>,
    },
    /// `size` is the operand size for `EQUALTT` / `NEQUALTT`, else 0.
    Binary {
        op: Opcode,
        size: u32,
        lhs: Box<TExpr>,
        rhs: Box<TExpr>,
    },
    And(Box<TExpr>, Box<TExpr>),
    Or(Box<TExpr>, Box<TExpr>),
    /// `place = value` (`op == None`) or `place op= value`.
    Assign {
        place: Place,
        op: Option<Opcode>,
        value: Box<TExpr>,
    },
    IncDec {
        place: Place,
        inc: bool,
        prefix: bool,
    },
    Ternary {
        cond: Box<TExpr>,
        then_expr: Box<TExpr>,
        else_expr: Box<TExpr>,
    },
}

/// A typed statement.
#[derive(Debug, Clone, PartialEq)]
pub enum TStmt {
    Empty,
    Expr(TExpr),
    /// One or more declarators, in order.
    Decl(Vec<(VarId, Ty, Option<TExpr>)>),
    Block(Vec<TStmt>),
    If {
        cond: TExpr,
        then_branch: Box<TStmt>,
        else_branch: Option<Box<TStmt>>,
    },
    While {
        cond: TExpr,
        body: Box<TStmt>,
    },
    DoWhile {
        body: Box<TStmt>,
        cond: TExpr,
    },
    For {
        init: Option<TExpr>,
        cond: Option<TExpr>,
        step: Option<TExpr>,
        body: Box<TStmt>,
    },
    Switch {
        scrutinee: TExpr,
        /// Case labels in source order: `(value, section)`; `None` is `default`.
        labels: Vec<(Option<i32>, usize)>,
        sections: Vec<Vec<TStmt>>,
    },
    Break,
    Continue,
    Return(Option<TExpr>),
}

/// A script global variable.
#[derive(Debug, Clone, PartialEq)]
pub struct GlobalVar {
    pub name: String,
    pub ty: Ty,
    pub init: Option<TExpr>,
}

/// A user function.
#[derive(Debug, Clone, PartialEq)]
pub struct FuncInfo {
    pub name: String,
    pub pos: Pos,
    pub ret: Ty,
    pub params: Vec<Ty>,
    /// Types of every local, parameters first.
    pub locals: Vec<Ty>,
    /// `None` until the definition is checked (a prototype never defined stays `None`).
    pub body: Option<Vec<TStmt>>,
    /// User functions this one calls, in order of first call in the source (arguments
    /// before the call that takes them).
    pub calls: Vec<usize>,
}

/// Which entry point the script has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Main,
    StartingConditional,
}

/// The checked program.
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub structs: Vec<StructInfo>,
    pub globals: Vec<GlobalVar>,
    pub functions: Vec<FuncInfo>,
    pub entry: usize,
    pub entry_kind: EntryKind,
    /// User functions called by global initialisers, in order.
    pub global_calls: Vec<usize>,
}

impl Checked {
    /// Size of a value of type `ty` in bytes.
    #[must_use]
    pub fn size(&self, ty: Ty) -> u32 {
        size_of(&self.structs, ty)
    }
}

fn size_of(structs: &[StructInfo], ty: Ty) -> u32 {
    match ty {
        Ty::Void | Ty::Action => 0,
        Ty::Vector => 12,
        Ty::Struct(i) => structs.get(i).map_or(0, |s| s.size),
        _ => 4,
    }
}

/// A compile-time constant.
#[derive(Debug, Clone, PartialEq)]
enum ConstVal {
    Int(i32),
    Float(f32),
    Str(Vec<u8>),
    Obj(i32),
    Vector([f32; 3]),
}

impl ConstVal {
    fn ty(&self) -> Ty {
        match self {
            Self::Int(_) => Ty::Int,
            Self::Float(_) => Ty::Float,
            Self::Str(_) => Ty::String,
            Self::Obj(_) => Ty::Object,
            Self::Vector(_) => Ty::Vector,
        }
    }

    fn to_expr(&self) -> TExpr {
        let kind = match self {
            Self::Int(v) => TExprKind::Int(*v),
            Self::Float(v) => TExprKind::Float(*v),
            Self::Str(s) => TExprKind::Str(s.clone()),
            Self::Obj(v) => TExprKind::Object(*v),
            Self::Vector(v) => TExprKind::Vector(Box::new(v.map(|c| TExpr {
                ty: Ty::Float,
                kind: TExprKind::Float(c),
            }))),
        };
        TExpr {
            ty: self.ty(),
            kind,
        }
    }
}

fn nss_ty(t: NssType) -> Ty {
    match t {
        NssType::Void => Ty::Void,
        NssType::Int => Ty::Int,
        NssType::Float => Ty::Float,
        NssType::String => Ty::String,
        NssType::Object => Ty::Object,
        NssType::Vector => Ty::Vector,
        NssType::Effect => Ty::Effect,
        NssType::Event => Ty::Event,
        NssType::Location => Ty::Location,
        NssType::Talent => Ty::Talent,
        NssType::Action => Ty::Action,
    }
}

fn latin1(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect()
}

fn err<T>(pos: &Pos, msg: impl Into<String>) -> Result<T, CompileError> {
    Err(CompileError::Semantic {
        pos: pos.clone(),
        msg: msg.into(),
    })
}

/// A global name.
#[derive(Debug, Clone)]
enum GlobalSym {
    Const(ConstVal),
    Var(u32),
}

#[derive(Debug, Clone)]
struct Sig {
    name: String,
    pos: Pos,
    ret: Ty,
    params: Vec<(Ty, Option<ast::Expr>)>,
    defined: bool,
}

struct Checker<'a> {
    nss: &'a NssFile,
    structs: Vec<StructInfo>,
    struct_ids: BTreeMap<String, usize>,
    globals: Vec<GlobalVar>,
    /// Constant value of a global whose initialiser is constant (for case labels).
    global_consts: Vec<Option<ConstVal>>,
    global_syms: BTreeMap<String, GlobalSym>,
    routines: BTreeMap<&'a str, usize>,
    sigs: Vec<Sig>,
    func_ids: BTreeMap<String, usize>,
    // Per-function state.
    scopes: Vec<Vec<(String, VarId)>>,
    locals: Vec<Ty>,
    ret: Ty,
    loop_depth: usize,
    switch_depth: usize,
    in_function: bool,
    calls: Vec<usize>,
    global_calls_saved: Vec<usize>,
}

/// Check `program` against the engine declarations `nwscript`.
///
/// # Errors
/// [`CompileError::Semantic`] with the position of the first problem, or
/// [`CompileError::NoEntryPoint`].
pub fn check(program: &ast::Program, nwscript: &NssFile) -> Result<Checked, CompileError> {
    let mut routines = BTreeMap::new();
    for (i, r) in nwscript.routines.iter().enumerate() {
        routines.entry(r.name.as_str()).or_insert(i);
    }
    let mut c = Checker {
        nss: nwscript,
        structs: Vec::new(),
        struct_ids: BTreeMap::new(),
        globals: Vec::new(),
        global_consts: Vec::new(),
        global_syms: BTreeMap::new(),
        routines,
        sigs: Vec::new(),
        func_ids: BTreeMap::new(),
        scopes: Vec::new(),
        locals: Vec::new(),
        ret: Ty::Void,
        loop_depth: 0,
        switch_depth: 0,
        in_function: false,
        calls: Vec::new(),
        global_calls_saved: Vec::new(),
    };
    c.run(program)
}

impl Checker<'_> {
    fn run(&mut self, program: &ast::Program) -> Result<Checked, CompileError> {
        // Structs, then function signatures, so declaration order does not matter for either
        // (an include may name a struct in a prototype before another include defines it).
        let defs: Vec<&ast::StructDef> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Struct(s) => Some(s),
                _ => None,
            })
            .collect();
        for s in &defs {
            if self.struct_ids.contains_key(&s.name) {
                return err(&s.pos, format!("struct `{}` is already defined", s.name));
            }
            self.struct_ids.insert(s.name.clone(), self.structs.len());
            self.structs.push(StructInfo {
                name: s.name.clone(),
                fields: Vec::new(),
                size: 0,
            });
        }
        // Lay out structs whose member structs are laid out, until none is left.
        let mut done = vec![false; defs.len()];
        loop {
            let mut progress = false;
            for (i, s) in defs.iter().enumerate() {
                if !done[i] && self.layout_struct(i, s)? {
                    done[i] = true;
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        if let Some(i) = done.iter().position(|d| !d) {
            return err(
                &defs[i].pos,
                format!("struct `{}` contains itself", defs[i].name),
            );
        }
        for item in &program.items {
            if let Item::Function(f) = item {
                self.declare_function(f)?;
            }
        }
        // Globals in source order (the original compiler emits them before any function).
        for item in &program.items {
            if let Item::Var(v) = item {
                self.declare_global(v)?;
            }
        }
        let mut functions: Vec<FuncInfo> = self
            .sigs
            .iter()
            .map(|s| FuncInfo {
                name: s.name.clone(),
                pos: s.pos.clone(),
                ret: s.ret,
                params: s.params.iter().map(|p| p.0).collect(),
                locals: Vec::new(),
                body: None,
                calls: Vec::new(),
            })
            .collect();
        for item in &program.items {
            if let Item::Function(f) = item
                && let Some(body) = &f.body
            {
                let id = self.func_ids.get(&f.name).copied().unwrap_or(0);
                let stmts = self.function_body(f, body)?;
                if let Some(info) = functions.get_mut(id) {
                    info.locals = std::mem::take(&mut self.locals);
                    info.body = Some(stmts);
                    info.calls = std::mem::take(&mut self.calls);
                }
            }
        }
        let (entry, entry_kind) = if let Some(&i) = self.func_ids.get("main") {
            (i, EntryKind::Main)
        } else if let Some(&i) = self.func_ids.get("StartingConditional") {
            (i, EntryKind::StartingConditional)
        } else {
            return Err(CompileError::NoEntryPoint);
        };
        let info = &functions[entry];
        let want = match entry_kind {
            EntryKind::Main => Ty::Void,
            EntryKind::StartingConditional => Ty::Int,
        };
        if info.ret != want || !info.params.is_empty() {
            return err(
                &info.pos,
                format!("entry point `{}` has the wrong signature", info.name),
            );
        }
        if info.body.is_none() {
            return err(&info.pos, format!("`{}` has no body", info.name));
        }
        Ok(Checked {
            structs: std::mem::take(&mut self.structs),
            globals: std::mem::take(&mut self.globals),
            functions,
            entry,
            entry_kind,
            global_calls: std::mem::take(&mut self.global_calls_saved),
        })
    }

    // ---------------------------------------------------------------- declarations

    fn ty(&self, t: &Type, pos: &Pos) -> Result<Ty, CompileError> {
        Ok(match t {
            Type::Void => Ty::Void,
            Type::Int => Ty::Int,
            Type::Float => Ty::Float,
            Type::String => Ty::String,
            Type::Object => Ty::Object,
            Type::Vector => Ty::Vector,
            Type::Effect => Ty::Effect,
            Type::Event => Ty::Event,
            Type::Location => Ty::Location,
            Type::Talent => Ty::Talent,
            Type::Action => Ty::Action,
            Type::ItemProperty => return err(pos, "`itemproperty` is not a KotOR I type"),
            Type::Struct(name) => match self.struct_ids.get(name) {
                Some(&i) => Ty::Struct(i),
                None => return err(pos, format!("unknown struct `{name}`")),
            },
        })
    }

    fn size(&self, ty: Ty) -> u32 {
        size_of(&self.structs, ty)
    }

    fn type_name(&self, ty: Ty) -> String {
        match ty {
            Ty::Void => "void".into(),
            Ty::Int => "int".into(),
            Ty::Float => "float".into(),
            Ty::String => "string".into(),
            Ty::Object => "object".into(),
            Ty::Vector => "vector".into(),
            Ty::Effect => "effect".into(),
            Ty::Event => "event".into(),
            Ty::Location => "location".into(),
            Ty::Talent => "talent".into(),
            Ty::Action => "action".into(),
            Ty::Struct(i) => format!(
                "struct {}",
                self.structs.get(i).map_or("?", |s| s.name.as_str())
            ),
        }
    }

    /// Lay out struct `id`; `false` while a member struct is not laid out yet.
    fn layout_struct(&mut self, id: usize, s: &ast::StructDef) -> Result<bool, CompileError> {
        let mut fields: Vec<(String, Ty, u32)> = Vec::new();
        let mut offset = 0u32;
        for f in &s.fields {
            let ty = self.ty(&f.ty, &f.pos)?;
            if matches!(ty, Ty::Void | Ty::Action) {
                return err(&f.pos, format!("field `{}` cannot have this type", f.name));
            }
            if let Ty::Struct(j) = ty
                && (j == id || self.structs[j].fields.is_empty())
            {
                if j == id {
                    return err(&f.pos, format!("struct `{}` contains itself", s.name));
                }
                return Ok(false);
            }
            if fields.iter().any(|(n, _, _)| *n == f.name) {
                return err(&f.pos, format!("duplicate field `{}`", f.name));
            }
            fields.push((f.name.clone(), ty, offset));
            offset = offset.saturating_add(self.size(ty));
            if offset > MAX_VALUE_SIZE {
                return err(&s.pos, format!("struct `{}` is too large", s.name));
            }
        }
        if fields.is_empty() {
            return err(&s.pos, format!("struct `{}` has no members", s.name));
        }
        self.structs[id].fields = fields;
        self.structs[id].size = offset;
        Ok(true)
    }

    fn declare_function(&mut self, f: &ast::Function) -> Result<(), CompileError> {
        if self.routines.contains_key(f.name.as_str()) {
            return err(&f.pos, format!("`{}` is already an engine routine", f.name));
        }
        let ret = self.ty(&f.ret, &f.pos)?;
        if ret == Ty::Action {
            return err(&f.pos, "a function cannot return `action`");
        }
        let mut params = Vec::new();
        let mut seen_default = false;
        for p in &f.params {
            let ty = self.ty(&p.ty, &p.pos)?;
            if matches!(ty, Ty::Void | Ty::Action) {
                return err(&p.pos, "a parameter cannot have this type");
            }
            if p.default.is_some() {
                seen_default = true;
            } else if seen_default {
                return err(
                    &p.pos,
                    "a parameter without a default cannot follow one with a default",
                );
            }
            params.push((ty, p.default.clone()));
        }
        let defined = f.body.is_some();
        if let Some(&id) = self.func_ids.get(&f.name) {
            let old = &mut self.sigs[id];
            let same = old.ret == ret
                && old.params.len() == params.len()
                && old.params.iter().zip(&params).all(|(a, b)| a.0 == b.0);
            if !same {
                return err(
                    &f.pos,
                    format!("`{}` does not match its earlier declaration", f.name),
                );
            }
            if defined && old.defined {
                return err(&f.pos, format!("`{}` is already defined", f.name));
            }
            for (o, n) in old.params.iter_mut().zip(params) {
                if o.1.is_none() {
                    o.1 = n.1;
                }
            }
            old.defined |= defined;
            if defined {
                old.pos = f.pos.clone();
            }
            return Ok(());
        }
        self.func_ids.insert(f.name.clone(), self.sigs.len());
        self.sigs.push(Sig {
            name: f.name.clone(),
            pos: f.pos.clone(),
            ret,
            params,
            defined,
        });
        Ok(())
    }

    fn declare_global(&mut self, v: &ast::VarDecl) -> Result<(), CompileError> {
        let ty = self.ty(&v.ty, &v.pos)?;
        if matches!(ty, Ty::Void | Ty::Action) {
            return err(&v.pos, "a variable cannot have this type");
        }
        for d in &v.declarators {
            if self.global_syms.contains_key(&d.name) {
                return err(&d.pos, format!("`{}` is already defined", d.name));
            }
            let init = match &d.init {
                Some(e) => {
                    let t = self.expr(e)?;
                    self.expect_ty(&t, ty, &e.pos)?;
                    Some(t)
                }
                None => None,
            };
            let cval = d.init.as_ref().and_then(|e| self.const_eval(e).ok());
            if v.is_const {
                match cval {
                    Some(c) if c.ty() == ty => {
                        self.global_syms.insert(d.name.clone(), GlobalSym::Const(c));
                        continue;
                    }
                    _ => return err(&d.pos, "a `const` needs a constant initialiser"),
                }
            }
            let idx = u32::try_from(self.globals.len()).unwrap_or(u32::MAX);
            self.global_syms.insert(d.name.clone(), GlobalSym::Var(idx));
            self.globals.push(GlobalVar {
                name: d.name.clone(),
                ty,
                init,
            });
            self.global_consts.push(cval);
        }
        Ok(())
    }

    // ---------------------------------------------------------------- functions

    fn function_body(
        &mut self,
        f: &ast::Function,
        body: &ast::Block,
    ) -> Result<Vec<TStmt>, CompileError> {
        let id = self.func_ids.get(&f.name).copied().unwrap_or(0);
        let sig = self.sigs[id].clone();
        self.locals.clear();
        self.global_calls_saved.append(&mut self.calls);
        self.scopes = vec![Vec::new()];
        self.ret = sig.ret;
        self.loop_depth = 0;
        self.switch_depth = 0;
        self.in_function = true;
        for (p, (ty, _)) in f.params.iter().zip(&sig.params) {
            let vid = self.new_local(*ty);
            if let Some(name) = &p.name {
                if self.scopes[0].iter().any(|(n, _)| n == name) {
                    return err(&p.pos, format!("duplicate parameter `{name}`"));
                }
                self.scopes[0].push((name.clone(), vid));
            }
        }
        // The body is a scope of its own inside the parameters' one: a local may shadow a
        // parameter (the original compiler accepts it).
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        for s in &body.stmts {
            out.push(self.stmt(s)?);
        }
        if sig.ret != Ty::Void && !body.stmts.iter().any(always_returns) {
            return err(
                &f.pos,
                format!("`{}`: not all control paths return a value", f.name),
            );
        }
        self.scopes.clear();
        self.in_function = false;
        Ok(out)
    }

    fn new_local(&mut self, ty: Ty) -> VarId {
        let id = u32::try_from(self.locals.len()).unwrap_or(u32::MAX);
        self.locals.push(ty);
        id
    }

    // ---------------------------------------------------------------- statements

    fn block(&mut self, stmts: &[ast::Stmt]) -> Result<Vec<TStmt>, CompileError> {
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        let r = (|| {
            for s in stmts {
                out.push(self.stmt(s)?);
            }
            Ok(())
        })();
        self.scopes.pop();
        r.map(|()| out)
    }

    fn cond(&mut self, e: &ast::Expr) -> Result<TExpr, CompileError> {
        let t = self.expr(e)?;
        if t.ty != Ty::Int {
            return err(&e.pos, "a condition must be an `int`");
        }
        Ok(t)
    }

    fn local_decl(&mut self, v: &ast::VarDecl) -> Result<TStmt, CompileError> {
        let ty = self.ty(&v.ty, &v.pos)?;
        if matches!(ty, Ty::Void | Ty::Action) {
            return err(&v.pos, "a variable cannot have this type");
        }
        let mut out = Vec::new();
        for d in &v.declarators {
            if self
                .scopes
                .last()
                .is_some_and(|s| s.iter().any(|(n, _)| *n == d.name))
            {
                return err(
                    &d.pos,
                    format!("`{}` is already defined in this scope", d.name),
                );
            }
            let init = match &d.init {
                Some(e) => {
                    let t = self.expr(e)?;
                    self.expect_ty(&t, ty, &e.pos)?;
                    Some(t)
                }
                None => None,
            };
            let vid = self.new_local(ty);
            if let Some(s) = self.scopes.last_mut() {
                s.push((d.name.clone(), vid));
            }
            out.push((vid, ty, init));
        }
        Ok(TStmt::Decl(out))
    }

    fn stmt(&mut self, s: &ast::Stmt) -> Result<TStmt, CompileError> {
        Ok(match &s.kind {
            StmtKind::Empty => TStmt::Empty,
            StmtKind::Block(b) => TStmt::Block(self.block(&b.stmts)?),
            StmtKind::Decl(v) => self.local_decl(v)?,
            StmtKind::Expr(e) => TStmt::Expr(self.expr_any(e)?),
            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond = self.cond(cond)?;
                let then_branch = Box::new(self.sub_stmt(then_branch)?);
                let else_branch = match else_branch {
                    Some(e) => Some(Box::new(self.sub_stmt(e)?)),
                    None => None,
                };
                TStmt::If {
                    cond,
                    then_branch,
                    else_branch,
                }
            }
            StmtKind::While { cond, body } => {
                let cond = self.cond(cond)?;
                self.loop_depth += 1;
                let body = self.sub_stmt(body);
                self.loop_depth -= 1;
                TStmt::While {
                    cond,
                    body: Box::new(body?),
                }
            }
            StmtKind::DoWhile { body, cond } => {
                self.loop_depth += 1;
                let body = self.sub_stmt(body);
                self.loop_depth -= 1;
                let body = body?;
                TStmt::DoWhile {
                    body: Box::new(body),
                    cond: self.cond(cond)?,
                }
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                self.scopes.push(Vec::new());
                let r = self.for_stmt(init.as_ref(), cond.as_ref(), step.as_ref(), body);
                self.scopes.pop();
                r?
            }
            StmtKind::Switch {
                scrutinee,
                sections,
            } => self.switch(scrutinee, sections)?,
            StmtKind::Break => {
                if self.loop_depth == 0 && self.switch_depth == 0 {
                    return err(&s.pos, "`break` outside a loop or switch");
                }
                TStmt::Break
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    return err(&s.pos, "`continue` outside a loop");
                }
                TStmt::Continue
            }
            StmtKind::Return(value) => {
                if !self.in_function {
                    return err(&s.pos, "`return` outside a function");
                }
                match (value, self.ret) {
                    (None, Ty::Void) => TStmt::Return(None),
                    (None, _) => return err(&s.pos, "`return` needs a value here"),
                    (Some(e), Ty::Void) => {
                        return err(&e.pos, "a `void` function cannot return a value");
                    }
                    (Some(e), want) => {
                        let t = self.expr(e)?;
                        self.expect_ty(&t, want, &e.pos)?;
                        TStmt::Return(Some(t))
                    }
                }
            }
        })
    }

    /// The body of `if` / loops: a block keeps its own scope; a lone statement does not.
    fn sub_stmt(&mut self, s: &ast::Stmt) -> Result<TStmt, CompileError> {
        self.stmt(s)
    }

    fn for_stmt(
        &mut self,
        init: Option<&ForInit>,
        cond: Option<&ast::Expr>,
        step: Option<&ast::Expr>,
        body: &ast::Stmt,
    ) -> Result<TStmt, CompileError> {
        let mut decl = None;
        let init = match init {
            None => None,
            Some(ForInit::Expr(e)) => Some(self.expr_any(e)?),
            Some(ForInit::Decl(v)) => {
                decl = Some(self.local_decl(v)?);
                None
            }
        };
        let cond = match cond {
            Some(c) => Some(self.cond(c)?),
            None => None,
        };
        let step = match step {
            Some(e) => Some(self.expr_any(e)?),
            None => None,
        };
        self.loop_depth += 1;
        let body = self.sub_stmt(body);
        self.loop_depth -= 1;
        let f = TStmt::For {
            init,
            cond,
            step,
            body: Box::new(body?),
        };
        Ok(match decl {
            Some(d) => TStmt::Block(vec![d, f]),
            None => f,
        })
    }

    fn switch(
        &mut self,
        scrutinee: &ast::Expr,
        sections: &[ast::SwitchSection],
    ) -> Result<TStmt, CompileError> {
        let scrut = self.expr(scrutinee)?;
        if scrut.ty != Ty::Int {
            return err(&scrutinee.pos, "`switch` needs an `int`");
        }
        let mut labels = Vec::new();
        let mut seen: Vec<Option<i32>> = Vec::new();
        for (i, sec) in sections.iter().enumerate() {
            for l in &sec.labels {
                let v = match &l.value {
                    None => None,
                    Some(e) => match self.const_eval(e) {
                        Ok(ConstVal::Int(v)) => Some(v),
                        Ok(_) => return err(&l.pos, "a case label must be an `int`"),
                        Err(_) => return err(&l.pos, "a case label must be a constant"),
                    },
                };
                // The original compiler accepts a repeated case value (the first one wins at
                // run time); only a second `default` is refused.
                if v.is_none() && seen.contains(&v) {
                    return err(&l.pos, "duplicate `default` label");
                }
                seen.push(v);
                labels.push((v, i));
            }
        }
        self.switch_depth += 1;
        self.scopes.push(Vec::new());
        let mut out = Vec::new();
        let r = (|| {
            let last = sections.len().saturating_sub(1);
            for (i, sec) in sections.iter().enumerate() {
                let mut stmts = Vec::new();
                for s in &sec.stmts {
                    // A later label would jump past the declaration, and the switch end would
                    // then drop a variable that was never pushed. The original compiler refuses
                    // this too; declare it inside a `{ }` block instead.
                    if i < last && matches!(s.kind, StmtKind::Decl(_)) {
                        return err(
                            &s.pos,
                            "a declaration in a `case` is skipped by a later label; put it in a `{ }` block",
                        );
                    }
                    stmts.push(self.stmt(s)?);
                }
                out.push(stmts);
            }
            Ok(())
        })();
        self.scopes.pop();
        self.switch_depth -= 1;
        r?;
        Ok(TStmt::Switch {
            scrutinee: scrut,
            labels,
            sections: out,
        })
    }

    // ---------------------------------------------------------------- expressions

    fn expect_ty(&self, t: &TExpr, want: Ty, pos: &Pos) -> Result<(), CompileError> {
        if t.ty == want {
            Ok(())
        } else {
            err(
                pos,
                format!(
                    "type mismatch: expected `{}`, found `{}`",
                    self.type_name(want),
                    self.type_name(t.ty)
                ),
            )
        }
    }

    /// An expression whose value is used: `void` is refused.
    fn expr(&mut self, e: &ast::Expr) -> Result<TExpr, CompileError> {
        let t = self.expr_any(e)?;
        if t.ty == Ty::Void {
            return err(&e.pos, "a `void` expression has no value");
        }
        Ok(t)
    }

    fn lookup_local(&self, name: &str) -> Option<VarId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.iter().rev().find(|(n, _)| n == name).map(|(_, v)| *v))
    }

    fn ident(&mut self, name: &str, pos: &Pos) -> Result<TExpr, CompileError> {
        if let Some(v) = self.lookup_local(name) {
            let ty = self.locals[v as usize];
            return Ok(TExpr {
                ty,
                kind: TExprKind::Load(Place {
                    var: VarRef::Local(v),
                    offset: 0,
                    size: self.size(ty),
                    whole: self.size(ty),
                }),
            });
        }
        match self.global_syms.get(name) {
            Some(GlobalSym::Var(i)) => {
                let ty = self.globals[*i as usize].ty;
                return Ok(TExpr {
                    ty,
                    kind: TExprKind::Load(Place {
                        var: VarRef::Global(*i),
                        offset: 0,
                        size: self.size(ty),
                        whole: self.size(ty),
                    }),
                });
            }
            Some(GlobalSym::Const(c)) => return Ok(c.to_expr()),
            None => {}
        }
        match self.engine_const(name, 0) {
            Some(c) => Ok(c.to_expr()),
            None => err(pos, format!("undefined identifier `{name}`")),
        }
    }

    /// An engine constant (or a built-in when `nwscript.nss` lacks it).
    fn engine_const(&self, name: &str, depth: usize) -> Option<ConstVal> {
        match name {
            "OBJECT_SELF" => return Some(ConstVal::Obj(0)),
            "OBJECT_INVALID" => return Some(ConstVal::Obj(1)),
            _ => {}
        }
        if depth > MAX_CONST_CHAIN {
            return None;
        }
        let Some(c) = self.nss.constants.iter().find(|c| c.name == name) else {
            return match name {
                "TRUE" => Some(ConstVal::Int(1)),
                "FALSE" => Some(ConstVal::Int(0)),
                _ => None,
            };
        };
        let ty = nss_ty(c.ty);
        let v = match &c.value {
            ConstValue::Int(v) => ConstVal::Int(*v),
            ConstValue::Float(v) => ConstVal::Float(*v),
            ConstValue::Str(s) => ConstVal::Str(latin1(s)),
            ConstValue::Vector(v) => ConstVal::Vector(*v),
            ConstValue::Ident(other) => self.engine_const(other, depth + 1)?,
        };
        Some(coerce_const(v, ty))
    }

    fn place_of(&mut self, e: &ast::Expr) -> Result<(Place, Ty), CompileError> {
        match &e.kind {
            ExprKind::Ident(name) => {
                let t = self.ident(name, &e.pos)?;
                match t.kind {
                    TExprKind::Load(p) => Ok((p, t.ty)),
                    _ => err(&e.pos, format!("`{name}` is a constant, not a variable")),
                }
            }
            ExprKind::Field { base, field } => {
                let (p, ty) = self.place_of(base)?;
                let (off, fty) = self.member(ty, field, &e.pos)?;
                Ok((
                    Place {
                        var: p.var,
                        offset: p.offset + off,
                        size: self.size(fty),
                        whole: p.whole,
                    },
                    fty,
                ))
            }
            _ => err(&e.pos, "not an assignable expression"),
        }
    }

    fn member(&self, ty: Ty, field: &str, pos: &Pos) -> Result<(u32, Ty), CompileError> {
        match ty {
            Ty::Vector => match field {
                "x" => Ok((0, Ty::Float)),
                "y" => Ok((4, Ty::Float)),
                "z" => Ok((8, Ty::Float)),
                _ => err(pos, format!("a vector has no member `{field}`")),
            },
            Ty::Struct(i) => self.structs[i]
                .fields
                .iter()
                .find(|(n, _, _)| n == field)
                .map(|(_, t, o)| (*o, *t))
                .map_or_else(
                    || {
                        err(
                            pos,
                            format!("`{}` has no member `{field}`", self.type_name(ty)),
                        )
                    },
                    Ok,
                ),
            _ => err(pos, format!("`{}` has no members", self.type_name(ty))),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn expr_any(&mut self, e: &ast::Expr) -> Result<TExpr, CompileError> {
        let pos = &e.pos;
        Ok(match &e.kind {
            ExprKind::Int(v) => TExpr {
                ty: Ty::Int,
                kind: TExprKind::Int(*v),
            },
            ExprKind::Float(v) => TExpr {
                ty: Ty::Float,
                kind: TExprKind::Float(*v),
            },
            ExprKind::Str(s) => TExpr {
                ty: Ty::String,
                kind: TExprKind::Str(latin1(s)),
            },
            ExprKind::Vector(parts) => {
                let mut out = Vec::with_capacity(3);
                for p in parts.iter() {
                    let t = self.expr(p)?;
                    let t = match (t.ty, &t.kind) {
                        (Ty::Float, _) => t,
                        // An integer literal component is a float literal.
                        (Ty::Int, TExprKind::Int(v)) => TExpr {
                            ty: Ty::Float,
                            #[allow(clippy::cast_precision_loss)]
                            kind: TExprKind::Float(*v as f32),
                        },
                        _ => return err(&p.pos, "a vector component must be a `float`"),
                    };
                    out.push(t);
                }
                let arr: [TExpr; 3] = out.try_into().map_err(|_| CompileError::Semantic {
                    pos: pos.clone(),
                    msg: "a vector has three components".into(),
                })?;
                TExpr {
                    ty: Ty::Vector,
                    kind: TExprKind::Vector(Box::new(arr)),
                }
            }
            ExprKind::Ident(name) => self.ident(name, pos)?,
            ExprKind::Call { name, args } => self.call(name, args, pos)?,
            // The original compiler reads a member by copying the whole variable and cutting
            // the member out with `DESTRUCT`, for variables and rvalues alike.
            ExprKind::Field { base, field } => {
                {
                    let b = self.expr(base)?;
                    let (off, fty) = self.member(b.ty, field, pos)?;
                    // Fold nested members of one rvalue into one DESTRUCT.
                    let (base, offset) = match b.kind {
                        TExprKind::Member { base, offset } => (base, offset + off),
                        kind => (Box::new(TExpr { ty: b.ty, kind }), off),
                    };
                    TExpr {
                        ty: fty,
                        kind: TExprKind::Member { base, offset },
                    }
                }
            }
            ExprKind::Unary { op, operand } => {
                let o = self.expr(operand)?;
                let (opc, ty) = match (op, o.ty) {
                    (UnOp::Neg, Ty::Int) => (Opcode::NegI, Ty::Int),
                    (UnOp::Neg, Ty::Float) => (Opcode::NegF, Ty::Float),
                    (UnOp::Not, Ty::Int) => (Opcode::NotI, Ty::Int),
                    (UnOp::BitNot, Ty::Int) => (Opcode::CompI, Ty::Int),
                    _ => {
                        return err(
                            pos,
                            format!("operator cannot apply to `{}`", self.type_name(o.ty)),
                        );
                    }
                };
                TExpr {
                    ty,
                    kind: TExprKind::Unary {
                        op: opc,
                        operand: Box::new(o),
                    },
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let l = self.expr(lhs)?;
                let r = self.expr(rhs)?;
                match op {
                    BinOp::And | BinOp::Or => {
                        if l.ty != Ty::Int || r.ty != Ty::Int {
                            return err(pos, "`&&` and `||` need `int` operands");
                        }
                        let (l, r) = (Box::new(l), Box::new(r));
                        TExpr {
                            ty: Ty::Int,
                            kind: if *op == BinOp::And {
                                TExprKind::And(l, r)
                            } else {
                                TExprKind::Or(l, r)
                            },
                        }
                    }
                    _ => {
                        let Some((opc, ty)) = binary_op(*op, l.ty, r.ty) else {
                            return err(
                                pos,
                                format!(
                                    "type mismatch: `{}` and `{}`",
                                    self.type_name(l.ty),
                                    self.type_name(r.ty)
                                ),
                            );
                        };
                        let size = if matches!(opc, Opcode::EqualTT | Opcode::NEqualTT) {
                            self.size(l.ty)
                        } else {
                            0
                        };
                        TExpr {
                            ty,
                            kind: TExprKind::Binary {
                                op: opc,
                                size,
                                lhs: Box::new(l),
                                rhs: Box::new(r),
                            },
                        }
                    }
                }
            }
            ExprKind::Assign { op, target, value } => {
                let (place, ty) = self.place_of(target)?;
                let v = self.expr(value)?;
                let opc = match op.binop() {
                    None => {
                        self.expect_ty(&v, ty, &value.pos)?;
                        None
                    }
                    Some(b) => match binary_op(b, ty, v.ty) {
                        Some((opc, rty)) if rty == ty => Some(opc),
                        _ => {
                            return err(
                                pos,
                                format!(
                                    "type mismatch: `{}` {} `{}`",
                                    self.type_name(ty),
                                    assign_name(*op),
                                    self.type_name(v.ty)
                                ),
                            );
                        }
                    },
                };
                TExpr {
                    ty,
                    kind: TExprKind::Assign {
                        place,
                        op: opc,
                        value: Box::new(v),
                    },
                }
            }
            ExprKind::IncDec { op, prefix, target } => {
                let (place, ty) = self.place_of(target)?;
                if ty != Ty::Int {
                    return err(pos, "`++` and `--` need an `int` variable");
                }
                TExpr {
                    ty,
                    kind: TExprKind::IncDec {
                        place,
                        inc: *op == IncDec::Inc,
                        prefix: *prefix,
                    },
                }
            }
            ExprKind::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                let c = self.cond(cond)?;
                let a = self.expr(then_expr)?;
                let b = self.expr(else_expr)?;
                if a.ty != b.ty {
                    return err(pos, "the branches of `?:` have different types");
                }
                TExpr {
                    ty: a.ty,
                    kind: TExprKind::Ternary {
                        cond: Box::new(c),
                        then_expr: Box::new(a),
                        else_expr: Box::new(b),
                    },
                }
            }
        })
    }

    fn call(&mut self, name: &str, args: &[ast::Expr], pos: &Pos) -> Result<TExpr, CompileError> {
        if let Some(&fid) = self.func_ids.get(name) {
            let sig = self.sigs[fid].clone();
            if args.len() > sig.params.len() {
                return err(
                    pos,
                    format!(
                        "`{name}` takes {} arguments, {} given",
                        sig.params.len(),
                        args.len()
                    ),
                );
            }
            let mut out = Vec::new();
            for (i, (ty, default)) in sig.params.iter().enumerate() {
                let t = if let Some(a) = args.get(i) {
                    let t = self.expr(a)?;
                    self.expect_ty(&t, *ty, &a.pos)?;
                    t
                } else if let Some(d) = default {
                    // Defaults are checked at global scope: locals never shadow them. A constant
                    // default is emitted folded (`= -1` is `CONSTI -1`, unlike `-1` in a body).
                    let saved = std::mem::take(&mut self.scopes);
                    let t = match self.const_eval(d) {
                        Ok(c) => Ok(coerce_const(c, *ty).to_expr()),
                        Err(()) => err(&d.pos, "a default value must be a constant"),
                    };
                    self.scopes = saved;
                    let t = t?;
                    self.expect_ty(&t, *ty, &d.pos)?;
                    t
                } else {
                    return err(
                        pos,
                        format!(
                            "`{name}` takes at least {} arguments, {} given",
                            sig.params.iter().filter(|p| p.1.is_none()).count(),
                            args.len()
                        ),
                    );
                };
                out.push(t);
            }
            if !self.calls.contains(&fid) {
                self.calls.push(fid);
            }
            return Ok(TExpr {
                ty: sig.ret,
                kind: TExprKind::Call {
                    func: fid,
                    args: out,
                },
            });
        }
        let Some(&rid) = self.routines.get(name) else {
            return err(pos, format!("undefined function `{name}`"));
        };
        let routine = &self.nss.routines[rid];
        if args.len() > routine.params.len() {
            return err(
                pos,
                format!(
                    "`{name}` takes {} arguments, {} given",
                    routine.params.len(),
                    args.len()
                ),
            );
        }
        let params = routine.params.clone();
        let ret = nss_ty(routine.ret);
        let id = routine.id;
        let mut out = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let want = nss_ty(p.ty);
            if let Some(a) = args.get(i) {
                if want == Ty::Action {
                    out.push(TArg::Deferred(self.expr_any(a)?));
                } else {
                    let t = self.expr(a)?;
                    self.expect_ty(&t, want, &a.pos)?;
                    out.push(TArg::Value(t));
                }
            } else {
                let Some(d) = &p.default else {
                    return err(
                        pos,
                        format!(
                            "`{name}` takes at least {} arguments, {} given",
                            params.iter().filter(|p| p.default.is_none()).count(),
                            args.len()
                        ),
                    );
                };
                let c = match d {
                    DefaultValue::Int(v) => ConstVal::Int(*v),
                    DefaultValue::Float(v) => ConstVal::Float(*v),
                    DefaultValue::Str(s) => ConstVal::Str(latin1(s)),
                    DefaultValue::Vector(v) => ConstVal::Vector(*v),
                    DefaultValue::Ident(n) => match self.engine_const(n, 0) {
                        Some(c) => c,
                        None => {
                            return err(
                                pos,
                                format!("default `{n}` of `{name}` is not a known constant"),
                            );
                        }
                    },
                };
                let c = coerce_const(c, want);
                if c.ty() != want {
                    return err(pos, format!("default of `{name}` has the wrong type"));
                }
                out.push(TArg::Value(c.to_expr()));
            }
        }
        Ok(TExpr {
            ty: ret,
            kind: TExprKind::Action {
                routine: id,
                args: out,
            },
        })
    }

    // ---------------------------------------------------------------- constants

    /// Evaluate a constant expression (case labels, `const` globals).
    fn const_eval(&self, e: &ast::Expr) -> Result<ConstVal, ()> {
        Ok(match &e.kind {
            ExprKind::Int(v) => ConstVal::Int(*v),
            ExprKind::Float(v) => ConstVal::Float(*v),
            ExprKind::Str(s) => ConstVal::Str(latin1(s)),
            ExprKind::Vector(parts) => {
                let mut v = [0.0f32; 3];
                for (slot, p) in v.iter_mut().zip(parts.iter()) {
                    *slot = match self.const_eval(p)? {
                        ConstVal::Float(f) => f,
                        #[allow(clippy::cast_precision_loss)]
                        ConstVal::Int(i) => i as f32,
                        _ => return Err(()),
                    };
                }
                ConstVal::Vector(v)
            }
            ExprKind::Ident(name) => {
                if self.lookup_local(name).is_some() {
                    return Err(());
                }
                match self.global_syms.get(name) {
                    Some(GlobalSym::Const(c)) => c.clone(),
                    Some(GlobalSym::Var(i)) => self
                        .global_consts
                        .get(*i as usize)
                        .cloned()
                        .flatten()
                        .ok_or(())?,
                    None => self.engine_const(name, 0).ok_or(())?,
                }
            }
            ExprKind::Unary { op, operand } => match (op, self.const_eval(operand)?) {
                (UnOp::Neg, ConstVal::Int(v)) => ConstVal::Int(v.wrapping_neg()),
                (UnOp::Neg, ConstVal::Float(v)) => ConstVal::Float(-v),
                (UnOp::Not, ConstVal::Int(v)) => ConstVal::Int(i32::from(v == 0)),
                (UnOp::BitNot, ConstVal::Int(v)) => ConstVal::Int(!v),
                _ => return Err(()),
            },
            ExprKind::Binary { op, lhs, rhs } => {
                let (ConstVal::Int(a), ConstVal::Int(b)) =
                    (self.const_eval(lhs)?, self.const_eval(rhs)?)
                else {
                    return Err(());
                };
                ConstVal::Int(match op {
                    BinOp::Add => a.wrapping_add(b),
                    BinOp::Sub => a.wrapping_sub(b),
                    BinOp::Mul => a.wrapping_mul(b),
                    BinOp::Div => a.checked_div(b).ok_or(())?,
                    BinOp::Mod => a.checked_rem(b).ok_or(())?,
                    BinOp::Shl => cotoroid_ncs::vm::shift_left(a, b),
                    BinOp::Shr => cotoroid_ncs::vm::shift_right(a, b),
                    BinOp::UShr => cotoroid_ncs::vm::unsigned_shift_right(a, b),
                    BinOp::BitAnd => a & b,
                    BinOp::BitOr => a | b,
                    BinOp::BitXor => a ^ b,
                    BinOp::And => i32::from(a != 0 && b != 0),
                    BinOp::Or => i32::from(a != 0 || b != 0),
                    BinOp::Eq => i32::from(a == b),
                    BinOp::Ne => i32::from(a != b),
                    BinOp::Lt => i32::from(a < b),
                    BinOp::Le => i32::from(a <= b),
                    BinOp::Gt => i32::from(a > b),
                    BinOp::Ge => i32::from(a >= b),
                })
            }
            _ => return Err(()),
        })
    }
}

/// An engine constant declared with an int value but another type.
fn coerce_const(v: ConstVal, ty: Ty) -> ConstVal {
    match (v, ty) {
        (ConstVal::Int(i), Ty::Object) => ConstVal::Obj(i),
        #[allow(clippy::cast_precision_loss)]
        (ConstVal::Int(i), Ty::Float) => ConstVal::Float(i as f32),
        (v, _) => v,
    }
}

fn assign_name(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "=",
        AssignOp::Add => "+=",
        AssignOp::Sub => "-=",
        AssignOp::Mul => "*=",
        AssignOp::Div => "/=",
        AssignOp::Mod => "%=",
        AssignOp::And => "&=",
        AssignOp::Or => "|=",
        AssignOp::Xor => "^=",
        AssignOp::Shl => "<<=",
        AssignOp::Shr => ">>=",
        AssignOp::UShr => ">>>=",
    }
}

/// The opcode and result type of `l op r` (not `&&` / `||`).
fn binary_op(op: BinOp, l: Ty, r: Ty) -> Option<(Opcode, Ty)> {
    use Opcode as O;
    use Ty::{Float as F, Int as I, String as S, Vector as V};
    let engine_eq = |eq: bool| -> Option<Opcode> {
        Some(match (l, eq) {
            (Ty::Int, true) => O::EqualII,
            (Ty::Int, false) => O::NEqualII,
            (Ty::Float, true) => O::EqualFF,
            (Ty::Float, false) => O::NEqualFF,
            (Ty::String, true) => O::EqualSS,
            (Ty::String, false) => O::NEqualSS,
            (Ty::Object, true) => O::EqualOO,
            (Ty::Object, false) => O::NEqualOO,
            (Ty::Effect, true) => O::EqualEffEff,
            (Ty::Effect, false) => O::NEqualEffEff,
            (Ty::Event, true) => O::EqualEvtEvt,
            (Ty::Event, false) => O::NEqualEvtEvt,
            (Ty::Location, true) => O::EqualLocLoc,
            (Ty::Location, false) => O::NEqualLocLoc,
            (Ty::Talent, true) => O::EqualTalTal,
            (Ty::Talent, false) => O::NEqualTalTal,
            (Ty::Vector | Ty::Struct(_), true) => O::EqualTT,
            (Ty::Vector | Ty::Struct(_), false) => O::NEqualTT,
            _ => return None,
        })
    };
    Some(match op {
        BinOp::Eq | BinOp::Ne => {
            if l != r {
                return None;
            }
            (engine_eq(op == BinOp::Eq)?, I)
        }
        BinOp::Add => match (l, r) {
            (I, I) => (O::AddII, I),
            (F, F) => (O::AddFF, F),
            (I, F) => (O::AddIF, F),
            (F, I) => (O::AddFI, F),
            (S, S) => (O::AddSS, S),
            (V, V) => (O::AddVV, V),
            _ => return None,
        },
        BinOp::Sub => match (l, r) {
            (I, I) => (O::SubII, I),
            (F, F) => (O::SubFF, F),
            (I, F) => (O::SubIF, F),
            (F, I) => (O::SubFI, F),
            (V, V) => (O::SubVV, V),
            _ => return None,
        },
        BinOp::Mul => match (l, r) {
            (I, I) => (O::MulII, I),
            (F, F) => (O::MulFF, F),
            (I, F) => (O::MulIF, F),
            (F, I) => (O::MulFI, F),
            (V, F) => (O::MulVF, V),
            (F, V) => (O::MulFV, V),
            _ => return None,
        },
        BinOp::Div => match (l, r) {
            (I, I) => (O::DivII, I),
            (F, F) => (O::DivFF, F),
            (I, F) => (O::DivIF, F),
            (F, I) => (O::DivFI, F),
            (V, F) => (O::DivVF, V),
            _ => return None,
        },
        BinOp::Mod => match (l, r) {
            (I, I) => (O::ModII, I),
            _ => return None,
        },
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let (ii, ff) = match op {
                BinOp::Lt => (O::LtII, O::LtFF),
                BinOp::Le => (O::LeqII, O::LeqFF),
                BinOp::Gt => (O::GtII, O::GtFF),
                _ => (O::GeqII, O::GeqFF),
            };
            match (l, r) {
                (I, I) => (ii, I),
                (F, F) => (ff, I),
                _ => return None,
            }
        }
        BinOp::Shl | BinOp::Shr | BinOp::UShr | BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
            if (l, r) != (I, I) {
                return None;
            }
            let o = match op {
                BinOp::Shl => O::ShLeftII,
                BinOp::Shr => O::ShRightII,
                BinOp::UShr => O::UShRightII,
                BinOp::BitAnd => O::BoolAndII,
                BinOp::BitOr => O::IncOrII,
                _ => O::ExcOrII,
            };
            (o, I)
        }
        BinOp::And | BinOp::Or => return None,
    })
}

/// Conservative: does every path through `s` end in a `return`?
fn always_returns(s: &ast::Stmt) -> bool {
    match &s.kind {
        StmtKind::Return(_) => true,
        StmtKind::Block(b) => b.stmts.iter().any(always_returns),
        StmtKind::If {
            then_branch,
            else_branch: Some(e),
            ..
        } => always_returns(then_branch) && always_returns(e),
        StmtKind::Switch { sections, .. } => {
            // With a `default`, the last section returning covers fall-through; any section
            // ending in `break` would leave, so require no top-level `break` either.
            sections
                .iter()
                .any(|s| s.labels.iter().any(|l| l.value.is_none()))
                && sections
                    .last()
                    .is_some_and(|s| s.stmts.iter().any(always_returns))
                && !sections
                    .iter()
                    .any(|s| s.stmts.iter().any(|t| matches!(t.kind, StmtKind::Break)))
        }
        StmtKind::DoWhile { body, .. } => always_returns(body),
        _ => false,
    }
}
