// SPDX-License-Identifier: GPL-3.0-or-later
//
// The stack discipline starts from PyKotor's NSS compiler:
//   PyKotor `Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/classes.py`
//   (`CodeRoot.compile`, `CodeRoot.compile_jsr`, `CodeBlock.compile`, `EngineCallExpression`,
//   `ReturnStatement`, `SwitchStatement`; commit a1710587029c94d63d99897280b25eef4edee42f,
//   LGPL-3.0-or-later; Copyright the PyKotor contributors).
// The exact instruction shapes were then matched against NCS files produced by the original
// compiler (nwnnsscomp) where they differ from PyKotor: arguments of script functions are
// pushed last to first, the callee drops its parameters at its single exit, a `return` leaves
// its dead clean-up behind its jump, `if` always jumps over its (possibly empty) else part,
// `||` copies its left operand twice, and functions are laid out depth-first from the entry
// point, leaving out the ones never called.
//! Code generation: the typed tree of [`crate::sema`] to NCS bytes.
//!
//! # Stack model
//!
//! Inside a function, `depth` counts the bytes above the frame base. The caller reserves the
//! return value below the frame base, then pushes the arguments last to first, so parameter 0
//! is nearest the top. Locals are pushed where they are declared. A variable at frame position
//! `p` of `s` bytes is read with `CPTOPSP (p - depth), s`. Script globals live in the frame of
//! the `#globals` routine and are read through the base pointer (`CPTOPBP`).

use cotoroid_formats::ncs::{HEADER_LEN, Ncs, Opcode, Operands};

use crate::sema::{Checked, EntryKind, Place, TArg, TExpr, TExprKind, TStmt, Ty, VarRef};
use crate::{CompileError, Pos};

/// A label id.
type Label = u32;

#[derive(Debug, Clone)]
enum Item {
    Op(Opcode, Operands),
    Label(Label),
    Jump(Opcode, Label),
}

#[derive(Debug, Default)]
struct Asm {
    items: Vec<Item>,
    labels: u32,
}

impl Asm {
    fn label(&mut self) -> Label {
        self.labels += 1;
        self.labels
    }

    fn place(&mut self, l: Label) {
        self.items.push(Item::Label(l));
    }

    fn op(&mut self, op: Opcode, operands: Operands) {
        self.items.push(Item::Op(op, operands));
    }

    fn jump(&mut self, op: Opcode, l: Label) {
        self.items.push(Item::Jump(op, l));
    }

    fn finish(self) -> Result<Vec<(Opcode, Operands)>, CompileError> {
        let mut at = vec![None; self.labels as usize + 1];
        let mut offset = HEADER_LEN;
        for it in &self.items {
            match it {
                Item::Op(_, o) => offset += 2 + o.encoded_len(),
                Item::Jump(..) => offset += 6,
                Item::Label(l) => {
                    if let Some(slot) = at.get_mut(*l as usize) {
                        *slot = Some(offset);
                    }
                }
            }
        }
        let mut out = Vec::with_capacity(self.items.len());
        let mut offset = HEADER_LEN;
        for it in self.items {
            match it {
                Item::Op(op, o) => {
                    offset += 2 + o.encoded_len();
                    out.push((op, o));
                }
                Item::Jump(op, l) => {
                    let target = at
                        .get(l as usize)
                        .copied()
                        .flatten()
                        .ok_or_else(|| internal("jump to an unplaced label"))?;
                    let dist =
                        i64::try_from(target).unwrap_or(0) - i64::try_from(offset).unwrap_or(0);
                    let dist = i32::try_from(dist).map_err(|_| limit())?;
                    offset += 6;
                    out.push((op, Operands::Jump(dist)));
                }
                Item::Label(_) => {}
            }
        }
        Ok(out)
    }
}

fn internal(msg: &str) -> CompileError {
    CompileError::Codegen {
        pos: Pos::default(),
        msg: format!("internal error: {msg}"),
    }
}

fn limit() -> CompileError {
    CompileError::Limit("script too large".into())
}

fn i32_of(v: u32) -> Result<i32, CompileError> {
    i32::try_from(v).map_err(|_| limit())
}

fn u16_of(v: u32) -> Result<u16, CompileError> {
    u16::try_from(v).map_err(|_| limit())
}

/// How script globals are reached.
#[derive(Debug, Clone, Copy)]
enum Globals {
    /// Inside the `#globals` routine: they are ordinary stack slots.
    Stack,
    /// From a function: through the base pointer; the value is the globals' total size.
    Bp(u32),
}

#[derive(Debug, Clone, Copy)]
struct Loop {
    brk: Label,
    /// `None` for a `switch`.
    cont: Option<Label>,
    brk_depth: i32,
    cont_depth: i32,
}

/// Code generation state of one function body (or the globals routine).
struct Gen<'a> {
    cx: &'a Checked,
    asm: &'a mut Asm,
    func_labels: &'a [Label],
    global_pos: &'a [i32],
    globals: Globals,
    depth: i32,
    var_pos: Vec<i32>,
    /// Bytes declared in each open block.
    scopes: Vec<i32>,
    loops: Vec<Loop>,
    /// `(exit label, return size, parameter bytes)`; `None` in deferred blocks and globals.
    ret: Option<(Label, u32, i32)>,
    /// Size of the return slot below the frame base (counted by `STORE_STATE`).
    ret_slot: i32,
}

/// Generate the NCS bytes of a checked program.
///
/// # Errors
/// [`CompileError::Codegen`] on an internal inconsistency, [`CompileError::Limit`] when the
/// script exceeds a format limit.
pub fn generate(cx: &Checked) -> Result<Vec<u8>, CompileError> {
    let ops = generate_ops(cx)?;
    let ncs = Ncs::assemble(ops).map_err(|e| CompileError::Limit(e.to_string()))?;
    ncs.to_bytes()
        .map_err(|e| CompileError::Limit(e.to_string()))
}

/// Generate the instruction list (tests compare it with expected listings).
///
/// # Errors
/// As [`generate`].
pub fn generate_ops(cx: &Checked) -> Result<Vec<(Opcode, Operands)>, CompileError> {
    let mut asm = Asm::default();
    let func_labels: Vec<Label> = cx.functions.iter().map(|_| asm.label()).collect();
    let sc = cx.entry_kind == EntryKind::StartingConditional;
    let entry_label = func_labels[cx.entry];

    // Global layout.
    let mut global_pos = Vec::with_capacity(cx.globals.len());
    let mut gsize = 0u32;
    for g in &cx.globals {
        global_pos.push(i32_of(gsize)?);
        gsize = gsize.checked_add(cx.size(g.ty)).ok_or_else(limit)?;
    }
    let has_globals = !cx.globals.is_empty();

    // Prologue.
    if sc {
        asm.op(Opcode::RsAddI, Operands::None);
    }
    let globals_label = asm.label();
    asm.jump(
        Opcode::Jsr,
        if has_globals {
            globals_label
        } else {
            entry_label
        },
    );
    asm.op(Opcode::Retn, Operands::None);

    let mut global_calls = Vec::new();
    if has_globals {
        asm.place(globals_label);
        let mut g = Gen::new(
            cx,
            &mut asm,
            &func_labels,
            &global_pos,
            Globals::Stack,
            None,
        );
        for (i, gv) in cx.globals.iter().enumerate() {
            g.declare(i, gv.ty, gv.init.as_ref(), true)?;
        }
        global_calls.clone_from(&cx.global_calls);
        let gsz = i32_of(gsize)?;
        asm.op(Opcode::SaveBp, Operands::None);
        if sc {
            asm.op(Opcode::RsAddI, Operands::None);
        }
        asm.jump(Opcode::Jsr, entry_label);
        if sc {
            asm.op(
                Opcode::CpDownSp,
                Operands::Stack {
                    offset: -(gsz + 12),
                    size: 4,
                },
            );
            asm.op(Opcode::MovSp, Operands::Offset(-4));
        }
        asm.op(Opcode::RestoreBp, Operands::None);
        if gsz != 0 {
            asm.op(Opcode::MovSp, Operands::Offset(-gsz));
        }
        asm.op(Opcode::Retn, Operands::None);
    }

    let globals = if has_globals {
        Globals::Bp(gsize)
    } else {
        Globals::Bp(0)
    };
    // Functions depth-first from the entry point, in order of first call.
    let mut emitted = vec![false; cx.functions.len()];
    let mut stack: Vec<(Vec<usize>, usize)> = Vec::new();
    emitted[cx.entry] = true;
    let calls = function(cx, &mut asm, &func_labels, &global_pos, globals, cx.entry)?;
    stack.push((calls, 0));
    let mut roots = global_calls.into_iter();
    loop {
        let next = match stack.last_mut() {
            Some((calls, i)) => {
                if let Some(&c) = calls.get(*i) {
                    *i += 1;
                    Some(c)
                } else {
                    stack.pop();
                    continue;
                }
            }
            None => match roots.next() {
                Some(c) => Some(c),
                None => break,
            },
        };
        if let Some(f) = next
            && !emitted[f]
        {
            emitted[f] = true;
            let calls = function(cx, &mut asm, &func_labels, &global_pos, globals, f)?;
            stack.push((calls, 0));
        }
    }
    asm.finish()
}

fn function(
    cx: &Checked,
    asm: &mut Asm,
    func_labels: &[Label],
    global_pos: &[i32],
    globals: Globals,
    f: usize,
) -> Result<Vec<usize>, CompileError> {
    let info = &cx.functions[f];
    let Some(body) = &info.body else {
        return Err(CompileError::Semantic {
            pos: info.pos.clone(),
            msg: format!("`{}` is called but never defined", info.name),
        });
    };
    asm.place(func_labels[f]);
    let exit = asm.label();
    let ret_size = cx.size(info.ret);
    // Parameters: pushed last to first, so parameter 0 is on top.
    let mut var_pos = vec![0i32; info.locals.len()];
    let mut p = 0u32;
    for (i, ty) in info.params.iter().enumerate().rev() {
        if let Some(slot) = var_pos.get_mut(i) {
            *slot = i32_of(p)?;
        }
        p = p.checked_add(cx.size(*ty)).ok_or_else(limit)?;
    }
    let params = i32_of(p)?;
    let mut g = Gen::new(
        cx,
        asm,
        func_labels,
        global_pos,
        globals,
        Some((exit, ret_size, params)),
    );
    g.var_pos = var_pos;
    g.ret_slot = i32_of(ret_size)?;
    g.depth = params;
    g.block(body)?;
    let called = info.calls.clone();
    asm.place(exit);
    if params != 0 {
        asm.op(Opcode::MovSp, Operands::Offset(-params));
    }
    asm.op(Opcode::Retn, Operands::None);
    Ok(called)
}

fn rsadd(ty: Ty) -> Option<Opcode> {
    Some(match ty {
        Ty::Int => Opcode::RsAddI,
        Ty::Float => Opcode::RsAddF,
        Ty::String => Opcode::RsAddS,
        Ty::Object => Opcode::RsAddO,
        Ty::Effect => Opcode::RsAddEff,
        Ty::Event => Opcode::RsAddEvt,
        Ty::Location => Opcode::RsAddLoc,
        Ty::Talent => Opcode::RsAddTal,
        _ => return None,
    })
}

impl<'a> Gen<'a> {
    fn new(
        cx: &'a Checked,
        asm: &'a mut Asm,
        func_labels: &'a [Label],
        global_pos: &'a [i32],
        globals: Globals,
        ret: Option<(Label, u32, i32)>,
    ) -> Self {
        Self {
            cx,
            asm,
            func_labels,
            global_pos,
            globals,
            depth: 0,
            var_pos: Vec::new(),
            scopes: Vec::new(),
            loops: Vec::new(),
            ret,
            ret_slot: 0,
        }
    }

    fn op(&mut self, op: Opcode, operands: Operands) {
        self.asm.op(op, operands);
    }

    fn movsp(&mut self, bytes: i32) {
        if bytes != 0 {
            self.op(Opcode::MovSp, Operands::Offset(-bytes));
        }
    }

    fn size(&self, ty: Ty) -> Result<i32, CompileError> {
        i32_of(self.cx.size(ty))
    }

    /// Reserve an uninitialised value of `ty` (one `RSADDx` per scalar).
    fn reserve(&mut self, ty: Ty) -> Result<(), CompileError> {
        match ty {
            Ty::Vector => {
                for _ in 0..3 {
                    self.op(Opcode::RsAddF, Operands::None);
                }
            }
            Ty::Struct(i) => {
                let fields: Vec<Ty> = self.cx.structs[i].fields.iter().map(|f| f.1).collect();
                for f in fields {
                    self.reserve(f)?;
                }
                return Ok(());
            }
            _ => {
                if let Some(op) = rsadd(ty) {
                    self.op(op, Operands::None);
                } else {
                    return Err(internal("reserve of a type without storage"));
                }
            }
        }
        Ok(())
    }

    /// Declare a local (or a global in the globals routine) and run its initialiser.
    fn declare(
        &mut self,
        var: usize,
        ty: Ty,
        init: Option<&TExpr>,
        global: bool,
    ) -> Result<(), CompileError> {
        let size = self.size(ty)?;
        if !global {
            if let Some(slot) = self.var_pos.get_mut(var) {
                *slot = self.depth;
            }
            if let Some(s) = self.scopes.last_mut() {
                *s += size;
            }
        }
        self.reserve(ty)?;
        self.depth += size;
        if let Some(e) = init {
            self.expr(e)?;
            self.op(
                Opcode::CpDownSp,
                Operands::Stack {
                    offset: -2 * size,
                    size: u16_of(self.cx.size(ty))?,
                },
            );
            self.op(Opcode::MovSp, Operands::Offset(-size));
            self.depth -= size;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- statements

    fn block(&mut self, stmts: &[TStmt]) -> Result<(), CompileError> {
        self.scopes.push(0);
        for s in stmts {
            self.stmt(s)?;
        }
        let bytes = self.scopes.pop().unwrap_or(0);
        self.movsp(bytes);
        self.depth -= bytes;
        Ok(())
    }

    /// Evaluate an expression and drop its value.
    fn expr_stmt(&mut self, e: &TExpr) -> Result<(), CompileError> {
        self.expr(e)?;
        let s = self.size(e.ty)?;
        self.movsp(s);
        self.depth -= s;
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self, s: &TStmt) -> Result<(), CompileError> {
        match s {
            TStmt::Empty => {}
            TStmt::Expr(e) => self.expr_stmt(e)?,
            TStmt::Decl(decls) => {
                for (v, ty, init) in decls {
                    self.declare(*v as usize, *ty, init.as_ref(), false)?;
                }
            }
            TStmt::Block(b) => self.block(b)?,
            TStmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.expr(cond)?;
                let else_l = self.asm.label();
                let end = self.asm.label();
                self.asm.jump(Opcode::Jz, else_l);
                self.depth -= 4;
                self.stmt(then_branch)?;
                self.asm.jump(Opcode::Jmp, end);
                self.asm.place(else_l);
                if let Some(e) = else_branch {
                    self.stmt(e)?;
                }
                self.asm.place(end);
            }
            TStmt::While { cond, body } => {
                let top = self.asm.label();
                let end = self.asm.label();
                self.asm.place(top);
                self.expr(cond)?;
                self.asm.jump(Opcode::Jz, end);
                self.depth -= 4;
                self.loops.push(Loop {
                    brk: end,
                    cont: Some(top),
                    brk_depth: self.depth,
                    cont_depth: self.depth,
                });
                let r = self.stmt(body);
                self.loops.pop();
                r?;
                self.asm.jump(Opcode::Jmp, top);
                self.asm.place(end);
            }
            TStmt::DoWhile { body, cond } => {
                let top = self.asm.label();
                let cont = self.asm.label();
                let end = self.asm.label();
                self.asm.place(top);
                self.loops.push(Loop {
                    brk: end,
                    cont: Some(cont),
                    brk_depth: self.depth,
                    cont_depth: self.depth,
                });
                let r = self.stmt(body);
                self.loops.pop();
                r?;
                self.asm.place(cont);
                self.expr(cond)?;
                self.asm.jump(Opcode::Jz, end);
                self.depth -= 4;
                self.asm.jump(Opcode::Jmp, top);
                self.asm.place(end);
            }
            TStmt::For {
                init,
                cond,
                step,
                body,
            } => {
                if let Some(e) = init {
                    self.expr_stmt(e)?;
                }
                let top = self.asm.label();
                let cont = self.asm.label();
                let end = self.asm.label();
                self.asm.place(top);
                if let Some(c) = cond {
                    self.expr(c)?;
                    self.asm.jump(Opcode::Jz, end);
                    self.depth -= 4;
                }
                self.loops.push(Loop {
                    brk: end,
                    cont: Some(cont),
                    brk_depth: self.depth,
                    cont_depth: self.depth,
                });
                let r = self.stmt(body);
                self.loops.pop();
                r?;
                self.asm.place(cont);
                if let Some(e) = step {
                    self.expr_stmt(e)?;
                }
                self.asm.jump(Opcode::Jmp, top);
                self.asm.place(end);
            }
            TStmt::Switch {
                scrutinee,
                labels,
                sections,
            } => {
                self.expr(scrutinee)?;
                let end = self.asm.label();
                let sec_labels: Vec<Label> = sections.iter().map(|_| self.asm.label()).collect();
                let mut default = None;
                for (v, sec) in labels {
                    let Some(v) = v else {
                        default = Some(sec_labels[*sec]);
                        continue;
                    };
                    self.op(
                        Opcode::CpTopSp,
                        Operands::Stack {
                            offset: -4,
                            size: 4,
                        },
                    );
                    self.op(Opcode::ConstI, Operands::Int(*v));
                    self.op(Opcode::EqualII, Operands::None);
                    self.asm.jump(Opcode::Jnz, sec_labels[*sec]);
                }
                self.asm.jump(Opcode::Jmp, default.unwrap_or(end));
                let cont = self
                    .loops
                    .last()
                    .and_then(|l| l.cont.map(|c| (c, l.cont_depth)));
                self.loops.push(Loop {
                    brk: end,
                    cont: cont.map(|c| c.0),
                    brk_depth: self.depth,
                    cont_depth: cont.map_or(self.depth, |c| c.1),
                });
                self.scopes.push(0);
                let r = (|| {
                    for (i, sec) in sections.iter().enumerate() {
                        self.asm.place(sec_labels[i]);
                        for s in sec {
                            self.stmt(s)?;
                        }
                    }
                    Ok(())
                })();
                self.loops.pop();
                r?;
                let bytes = self.scopes.pop().unwrap_or(0);
                self.movsp(bytes);
                self.depth -= bytes;
                self.asm.place(end);
                self.op(Opcode::MovSp, Operands::Offset(-4));
                self.depth -= 4;
            }
            TStmt::Break => {
                let l = *self
                    .loops
                    .last()
                    .ok_or_else(|| internal("break outside loop"))?;
                self.movsp(self.depth - l.brk_depth);
                self.asm.jump(Opcode::Jmp, l.brk);
            }
            TStmt::Continue => {
                let l = *self
                    .loops
                    .last()
                    .ok_or_else(|| internal("continue outside loop"))?;
                let c = l.cont.ok_or_else(|| internal("continue outside loop"))?;
                self.movsp(self.depth - l.cont_depth);
                self.asm.jump(Opcode::Jmp, c);
            }
            TStmt::Return(value) => {
                let (exit, ret_size, params) = self
                    .ret
                    .ok_or_else(|| internal("return outside a function"))?;
                if let Some(v) = value {
                    self.expr(v)?;
                    let rs = i32_of(ret_size)?;
                    self.op(
                        Opcode::CpDownSp,
                        Operands::Stack {
                            offset: -(self.depth + rs),
                            size: u16_of(ret_size)?,
                        },
                    );
                    self.movsp(self.depth - params);
                    self.asm.jump(Opcode::Jmp, exit);
                    // The original compiler still drops the value after its jump.
                    self.movsp(rs);
                    self.depth -= rs;
                } else {
                    self.movsp(self.depth - params);
                    self.asm.jump(Opcode::Jmp, exit);
                }
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- expressions

    /// `(opcode, offset)` to read or write `place` with the stack at the current depth.
    fn locate(&self, place: &Place, write: bool) -> Result<(Opcode, i32), CompileError> {
        let off = i32_of(place.offset)?;
        match place.var {
            VarRef::Local(v) => {
                let p = *self
                    .var_pos
                    .get(v as usize)
                    .ok_or_else(|| internal("unknown local"))?;
                let op = if write {
                    Opcode::CpDownSp
                } else {
                    Opcode::CpTopSp
                };
                Ok((op, p + off - self.depth))
            }
            VarRef::Global(g) => {
                let p = *self
                    .global_pos
                    .get(g as usize)
                    .ok_or_else(|| internal("unknown global"))?;
                match self.globals {
                    Globals::Stack => {
                        let op = if write {
                            Opcode::CpDownSp
                        } else {
                            Opcode::CpTopSp
                        };
                        Ok((op, p + off - self.depth))
                    }
                    Globals::Bp(total) => {
                        let op = if write {
                            Opcode::CpDownBp
                        } else {
                            Opcode::CpTopBp
                        };
                        Ok((op, p + off - i32_of(total)?))
                    }
                }
            }
        }
    }

    /// Read `place`. A member is read as the original compiler does it: the whole variable,
    /// then `DESTRUCT` down to the member.
    fn load(&mut self, place: &Place) -> Result<(), CompileError> {
        let whole = Place {
            offset: 0,
            size: place.whole,
            ..*place
        };
        let (op, offset) = self.locate(&whole, false)?;
        self.op(
            op,
            Operands::Stack {
                offset,
                size: u16_of(place.whole)?,
            },
        );
        self.depth += i32_of(place.whole)?;
        if place.size != place.whole {
            self.op(
                Opcode::Destruct,
                Operands::Destruct {
                    size: u16_of(place.whole)?,
                    offset: i16::try_from(place.offset).map_err(|_| limit())?,
                    keep: u16_of(place.size)?,
                },
            );
            self.depth -= i32_of(place.whole)? - i32_of(place.size)?;
        }
        Ok(())
    }

    fn store(&mut self, place: &Place) -> Result<(), CompileError> {
        let (op, offset) = self.locate(place, true)?;
        self.op(
            op,
            Operands::Stack {
                offset,
                size: u16_of(place.size)?,
            },
        );
        Ok(())
    }

    fn incdec(&mut self, place: &Place, inc: bool) -> Result<(), CompileError> {
        let (op, offset) = self.locate(place, false)?;
        let op = match (op, inc) {
            (Opcode::CpTopBp, true) => Opcode::IncIBp,
            (Opcode::CpTopBp, false) => Opcode::DecIBp,
            (_, true) => Opcode::IncISp,
            (_, false) => Opcode::DecISp,
        };
        self.op(op, Operands::Offset(offset));
        Ok(())
    }

    #[allow(clippy::too_many_lines)]
    fn expr(&mut self, e: &TExpr) -> Result<(), CompileError> {
        match &e.kind {
            TExprKind::Int(v) => {
                self.op(Opcode::ConstI, Operands::Int(*v));
                self.depth += 4;
            }
            TExprKind::Float(v) => {
                self.op(Opcode::ConstF, Operands::Float(v.to_bits()));
                self.depth += 4;
            }
            TExprKind::Str(s) => {
                self.op(Opcode::ConstS, Operands::Str(s.clone()));
                self.depth += 4;
            }
            TExprKind::Object(v) => {
                self.op(Opcode::ConstO, Operands::Object(*v));
                self.depth += 4;
            }
            TExprKind::Vector(parts) => {
                for p in parts.iter() {
                    self.expr(p)?;
                }
            }
            TExprKind::Load(place) => self.load(place)?,
            TExprKind::Member { base, offset } => {
                self.expr(base)?;
                let total = self.cx.size(base.ty);
                let keep = self.cx.size(e.ty);
                self.op(
                    Opcode::Destruct,
                    Operands::Destruct {
                        size: u16_of(total)?,
                        offset: i16::try_from(*offset).map_err(|_| limit())?,
                        keep: u16_of(keep)?,
                    },
                );
                self.depth -= i32_of(total)? - i32_of(keep)?;
            }
            TExprKind::Call { func, args } => {
                let ret = self.cx.functions[*func].ret;
                if ret != Ty::Void {
                    self.reserve(ret)?;
                    self.depth += self.size(ret)?;
                }
                let before = self.depth;
                for a in args.iter().rev() {
                    self.expr(a)?;
                }
                let label = self.func_labels[*func];
                self.asm.jump(Opcode::Jsr, label);
                self.depth = before;
            }
            TExprKind::Action { routine, args } => {
                let before = self.depth;
                for a in args.iter().rev() {
                    match a {
                        TArg::Value(v) => self.expr(v)?,
                        TArg::Deferred(v) => self.deferred(v)?,
                    }
                }
                let arg_count = u8::try_from(args.len()).map_err(|_| limit())?;
                self.op(
                    Opcode::Action,
                    Operands::Action {
                        routine: *routine,
                        arg_count,
                    },
                );
                self.depth = before + self.size(e.ty)?;
            }
            TExprKind::Unary { op, operand } => {
                self.expr(operand)?;
                self.op(*op, Operands::None);
            }
            TExprKind::Binary { op, size, lhs, rhs } => {
                self.expr(lhs)?;
                self.expr(rhs)?;
                let operands = if matches!(op, Opcode::EqualTT | Opcode::NEqualTT) {
                    Operands::Size(u16_of(*size)?)
                } else {
                    Operands::None
                };
                self.op(*op, operands);
                self.depth -= self.size(lhs.ty)? + self.size(rhs.ty)?;
                self.depth += self.size(e.ty)?;
            }
            TExprKind::And(l, r) => {
                let end = self.asm.label();
                self.expr(l)?;
                self.op(
                    Opcode::CpTopSp,
                    Operands::Stack {
                        offset: -4,
                        size: 4,
                    },
                );
                self.asm.jump(Opcode::Jz, end);
                self.expr(r)?;
                self.op(Opcode::LogAndII, Operands::None);
                self.depth -= 4;
                self.asm.place(end);
            }
            TExprKind::Or(l, r) => {
                let rhs = self.asm.label();
                let end = self.asm.label();
                self.expr(l)?;
                self.op(
                    Opcode::CpTopSp,
                    Operands::Stack {
                        offset: -4,
                        size: 4,
                    },
                );
                self.asm.jump(Opcode::Jz, rhs);
                self.op(
                    Opcode::CpTopSp,
                    Operands::Stack {
                        offset: -4,
                        size: 4,
                    },
                );
                self.asm.jump(Opcode::Jz, end);
                self.asm.place(rhs);
                self.expr(r)?;
                self.asm.place(end);
                self.op(Opcode::LogOrII, Operands::None);
                self.depth -= 4;
            }
            TExprKind::Assign { place, op, value } => {
                if let Some(op) = op {
                    self.load(place)?;
                    self.expr(value)?;
                    self.op(*op, Operands::None);
                    self.depth -= self.size(value.ty)?;
                } else {
                    self.expr(value)?;
                }
                self.store(place)?;
            }
            TExprKind::IncDec { place, inc, prefix } => {
                if *prefix {
                    self.incdec(place, *inc)?;
                    self.load(place)?;
                } else {
                    self.load(place)?;
                    self.incdec(place, *inc)?;
                }
            }
            TExprKind::Ternary {
                cond,
                then_expr,
                else_expr,
            } => {
                let else_l = self.asm.label();
                let end = self.asm.label();
                self.expr(cond)?;
                self.asm.jump(Opcode::Jz, else_l);
                self.depth -= 4;
                self.expr(then_expr)?;
                self.asm.jump(Opcode::Jmp, end);
                self.depth -= self.size(then_expr.ty)?;
                self.asm.place(else_l);
                self.expr(else_expr)?;
                self.asm.place(end);
            }
        }
        Ok(())
    }

    /// An `action` argument: `STORE_STATE`, a jump over the deferred code, the code, `RETN`.
    fn deferred(&mut self, e: &TExpr) -> Result<(), CompileError> {
        let bp = match self.globals {
            Globals::Stack => 0,
            Globals::Bp(total) => total,
        };
        let sp = u32::try_from(self.depth + self.ret_slot)
            .map_err(|_| internal("negative stack depth"))?;
        self.op(Opcode::StoreState, Operands::StoreState { bp, sp });
        let after = self.asm.label();
        self.asm.jump(Opcode::Jmp, after);
        let saved_loops = std::mem::take(&mut self.loops);
        let saved_ret = self.ret.take();
        let saved_scopes = std::mem::take(&mut self.scopes);
        let depth = self.depth;
        let r = self.expr_stmt(e);
        self.loops = saved_loops;
        self.ret = saved_ret;
        self.scopes = saved_scopes;
        self.depth = depth;
        r?;
        self.op(Opcode::Retn, Operands::None);
        self.asm.place(after);
        Ok(())
    }
}
