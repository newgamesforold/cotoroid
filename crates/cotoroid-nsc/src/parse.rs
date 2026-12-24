// SPDX-License-Identifier: GPL-3.0-or-later
//
// The grammar is that of PyKotor's PLY parser:
//   PyKotor `Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/parser.py`
//   (commit a1710587029c94d63d99897280b25eef4edee42f, LGPL-3.0-or-later;
//   Copyright the PyKotor contributors),
// with KotOR.js `src/nwscript/compiler/NWScriptParser.ts` (GPL-3.0) as a second opinion.
// It is rewritten as recursive descent with the usual C precedence, and accepts a superset:
// any statement as the body of `if` / `else` / `while` / `for` / `do`, vector components
// that are expressions, several declarators at global scope, unnamed prototype parameters.
//! Recursive-descent parser: [`Token`]s to an [`ast::Program`].
//!
//! Precedence, loosest first: assignment (right), `?:` (right), `||`, `&&`, `|`, `^`, `&`,
//! `== !=`, `< > <= >=`, `<< >> >>>`, `+ -`, `* / %`, prefix `- ! ~ ++ --`, postfix
//! `.field ++ --` and calls.

use crate::ast::{
    AssignOp, BinOp, Block, CaseLabel, Declarator, Expr, ExprKind, Field, ForInit, Function,
    IncDec, Item, Param, Program, Stmt, StmtKind, StructDef, SwitchSection, Type, UnOp, VarDecl,
};
use crate::lex::{Keyword, Punct, TokKind, Token};
use crate::{CompileError, Pos};

/// Deepest nesting of statements or expressions.
pub const MAX_DEPTH: usize = 256;
/// Longest chain of one left-associative binary operator level (`a + b + c + ...`).
pub const MAX_CHAIN: usize = 4096;

/// Parse a token stream (as produced by [`crate::lex::lex`], ending in `Eof`).
///
/// # Errors
/// [`CompileError::Parse`] with the position of the offending token;
/// [`CompileError::Limit`] for nesting beyond [`MAX_DEPTH`].
pub fn parse(tokens: &[Token]) -> Result<Program, CompileError> {
    let eof = Token {
        kind: TokKind::Eof,
        pos: tokens.last().map(|t| t.pos.clone()).unwrap_or_default(),
    };
    let mut p = Parser {
        toks: tokens,
        i: 0,
        depth: 0,
        eof,
    };
    let mut items = Vec::new();
    while !matches!(p.peek().kind, TokKind::Eof) {
        items.push(p.item()?);
    }
    Ok(Program { items })
}

struct Parser<'a> {
    toks: &'a [Token],
    i: usize,
    depth: usize,
    eof: Token,
}

type Res<T> = Result<T, CompileError>;

fn describe(k: &TokKind) -> String {
    match k {
        TokKind::Ident(s) => format!("identifier `{s}`"),
        TokKind::Int(v) => format!("integer {v}"),
        TokKind::Float(v) => format!("float {v}"),
        TokKind::Str(_) => "string".to_string(),
        TokKind::Type(t) => format!("type {t:?}"),
        TokKind::Kw(k) => format!("keyword {k:?}"),
        TokKind::Punct(p) => format!("{p:?}"),
        TokKind::Eof => "end of file".to_string(),
    }
}

impl Parser<'_> {
    fn peek(&self) -> &Token {
        self.toks.get(self.i).unwrap_or(&self.eof)
    }

    fn peek_at(&self, n: usize) -> &TokKind {
        self.toks
            .get(self.i + n)
            .map_or(&self.eof.kind, |t| &t.kind)
    }

    fn pos(&self) -> Pos {
        self.peek().pos.clone()
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.i < self.toks.len() {
            self.i += 1;
        }
        t
    }

    fn fail<T>(&self, what: &str) -> Res<T> {
        let t = self.peek();
        Err(CompileError::Parse {
            pos: t.pos.clone(),
            msg: format!("expected {what}, found {}", describe(&t.kind)),
        })
    }

    fn at(&self, p: Punct) -> bool {
        matches!(&self.peek().kind, TokKind::Punct(q) if *q == p)
    }

    fn at_kw(&self, k: Keyword) -> bool {
        matches!(&self.peek().kind, TokKind::Kw(q) if *q == k)
    }

    fn eat(&mut self, p: Punct) -> bool {
        let hit = self.at(p);
        if hit {
            self.bump();
        }
        hit
    }

    fn expect(&mut self, p: Punct, what: &str) -> Res<Token> {
        if self.at(p) {
            Ok(self.bump())
        } else {
            self.fail(what)
        }
    }

    fn expect_ident(&mut self, what: &str) -> Res<(String, Pos)> {
        if let TokKind::Ident(_) = &self.peek().kind {
            let t = self.bump();
            if let TokKind::Ident(s) = t.kind {
                return Ok((s, t.pos));
            }
        }
        self.fail(what)
    }

    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(CompileError::Limit(format!(
                "{}: nesting too deep",
                self.peek().pos
            )));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    // ---- types ----

    /// True if the next tokens start a type: a type keyword, `struct`, or `Ident Ident`
    /// (a struct name used without `struct`).
    fn starts_type(&self) -> bool {
        match &self.peek().kind {
            TokKind::Type(_) | TokKind::Kw(Keyword::Struct) => true,
            TokKind::Ident(_) => matches!(self.peek_at(1), TokKind::Ident(_)),
            _ => false,
        }
    }

    fn parse_type(&mut self) -> Res<Type> {
        match self.peek().kind.clone() {
            TokKind::Type(t) => {
                self.bump();
                Ok(t)
            }
            TokKind::Kw(Keyword::Struct) => {
                self.bump();
                let (name, _) = self.expect_ident("a struct name")?;
                Ok(Type::Struct(name))
            }
            TokKind::Ident(name) => {
                self.bump();
                Ok(Type::Struct(name))
            }
            _ => self.fail("a type"),
        }
    }

    // ---- top level ----

    fn item(&mut self) -> Res<Item> {
        // `struct Name {` is a definition; `struct Name x` begins a declaration.
        if self.at_kw(Keyword::Struct)
            && matches!(self.peek_at(1), TokKind::Ident(_))
            && matches!(self.peek_at(2), TokKind::Punct(Punct::LBrace))
        {
            return self.struct_def().map(Item::Struct);
        }
        let pos = self.pos();
        let is_const = self.at_kw(Keyword::Const);
        if is_const {
            self.bump();
        }
        if !self.starts_type() {
            return self.fail("a declaration, function or struct");
        }
        let ty = self.parse_type()?;
        let (name, name_pos) = self.expect_ident("a name")?;
        if !is_const && self.at(Punct::LParen) {
            return self.function(ty, name, name_pos).map(Item::Function);
        }
        self.var_decl_rest(pos, is_const, ty, name, name_pos)
            .map(Item::Var)
    }

    fn struct_def(&mut self) -> Res<StructDef> {
        let pos = self.pos();
        self.bump(); // struct
        let (name, _) = self.expect_ident("a struct name")?;
        self.expect(Punct::LBrace, "`{`")?;
        let mut fields = Vec::new();
        while !self.at(Punct::RBrace) {
            if matches!(self.peek().kind, TokKind::Eof) {
                return self.fail("`}`");
            }
            let ty = self.parse_type()?;
            loop {
                let (fname, fpos) = self.expect_ident("a field name")?;
                fields.push(Field {
                    pos: fpos,
                    ty: ty.clone(),
                    name: fname,
                });
                if !self.eat(Punct::Comma) {
                    break;
                }
            }
            self.expect(Punct::Semi, "`;`")?;
        }
        self.bump(); // }
        self.expect(Punct::Semi, "`;` after struct definition")?;
        Ok(StructDef { pos, name, fields })
    }

    fn function(&mut self, ret: Type, name: String, pos: Pos) -> Res<Function> {
        self.expect(Punct::LParen, "`(`")?;
        let mut params = Vec::new();
        // `(void)` is an empty parameter list.
        if matches!(self.peek().kind, TokKind::Type(Type::Void))
            && matches!(self.peek_at(1), TokKind::Punct(Punct::RParen))
        {
            self.bump();
        }
        if !self.at(Punct::RParen) {
            loop {
                let ppos = self.pos();
                let ty = self.parse_type()?;
                let pname = if matches!(self.peek().kind, TokKind::Ident(_)) {
                    Some(self.expect_ident("a parameter name")?.0)
                } else {
                    None
                };
                let default = if self.eat(Punct::Assign) {
                    Some(self.expr_no_comma()?)
                } else {
                    None
                };
                params.push(Param {
                    pos: ppos,
                    ty,
                    name: pname,
                    default,
                });
                if !self.eat(Punct::Comma) {
                    break;
                }
            }
        }
        self.expect(Punct::RParen, "`)`")?;
        let body = if self.eat(Punct::Semi) {
            None
        } else if self.at(Punct::LBrace) {
            Some(self.block()?)
        } else {
            return self.fail("`;` or a function body");
        };
        Ok(Function {
            pos,
            ret,
            name,
            params,
            body,
        })
    }

    /// The declarators after the first name has been read; consumes the `;`.
    fn var_decl_rest(
        &mut self,
        pos: Pos,
        is_const: bool,
        ty: Type,
        first: String,
        first_pos: Pos,
    ) -> Res<VarDecl> {
        let mut declarators = Vec::new();
        let (mut name, mut npos) = (first, first_pos);
        loop {
            let init = if self.eat(Punct::Assign) {
                Some(self.expr_no_comma()?)
            } else {
                None
            };
            declarators.push(Declarator {
                pos: npos,
                name,
                init,
            });
            if !self.eat(Punct::Comma) {
                break;
            }
            (name, npos) = self.expect_ident("a variable name")?;
        }
        self.expect(Punct::Semi, "`;`")?;
        Ok(VarDecl {
            pos,
            is_const,
            ty,
            declarators,
        })
    }

    // ---- statements ----

    fn block(&mut self) -> Res<Block> {
        let pos = self.pos();
        self.expect(Punct::LBrace, "`{`")?;
        self.enter()?;
        let mut stmts = Vec::new();
        while !self.at(Punct::RBrace) {
            if matches!(self.peek().kind, TokKind::Eof) {
                return self.fail("`}`");
            }
            stmts.push(self.stmt()?);
        }
        self.bump();
        self.leave();
        Ok(Block { pos, stmts })
    }

    fn decl(&mut self) -> Res<VarDecl> {
        let pos = self.pos();
        let is_const = self.at_kw(Keyword::Const);
        if is_const {
            self.bump();
        }
        let ty = self.parse_type()?;
        let (name, npos) = self.expect_ident("a variable name")?;
        self.var_decl_rest(pos, is_const, ty, name, npos)
    }

    fn stmt(&mut self) -> Res<Stmt> {
        self.enter()?;
        let r = self.stmt_inner();
        self.leave();
        r
    }

    fn paren_cond(&mut self) -> Res<Expr> {
        self.expect(Punct::LParen, "`(`")?;
        let e = self.expr()?;
        self.expect(Punct::RParen, "`)`")?;
        Ok(e)
    }

    fn stmt_inner(&mut self) -> Res<Stmt> {
        let pos = self.pos();
        let mk = |kind| Stmt {
            pos: pos.clone(),
            kind,
        };
        match self.peek().kind.clone() {
            TokKind::Punct(Punct::Semi) => {
                self.bump();
                Ok(mk(StmtKind::Empty))
            }
            TokKind::Punct(Punct::LBrace) => Ok(mk(StmtKind::Block(self.block()?))),
            TokKind::Kw(Keyword::Const) => Ok(mk(StmtKind::Decl(self.decl()?))),
            TokKind::Kw(Keyword::Struct) | TokKind::Type(_) => Ok(mk(StmtKind::Decl(self.decl()?))),
            TokKind::Ident(_) if self.starts_type() => Ok(mk(StmtKind::Decl(self.decl()?))),
            TokKind::Kw(Keyword::If) => {
                self.bump();
                let cond = self.paren_cond()?;
                let then_branch = Box::new(self.stmt()?);
                let else_branch = if self.at_kw(Keyword::Else) {
                    self.bump();
                    Some(Box::new(self.stmt()?))
                } else {
                    None
                };
                Ok(mk(StmtKind::If {
                    cond,
                    then_branch,
                    else_branch,
                }))
            }
            TokKind::Kw(Keyword::While) => {
                self.bump();
                let cond = self.paren_cond()?;
                let body = Box::new(self.stmt()?);
                Ok(mk(StmtKind::While { cond, body }))
            }
            TokKind::Kw(Keyword::Do) => {
                self.bump();
                let body = Box::new(self.stmt()?);
                if !self.at_kw(Keyword::While) {
                    return self.fail("`while`");
                }
                self.bump();
                let cond = self.paren_cond()?;
                self.expect(Punct::Semi, "`;`")?;
                Ok(mk(StmtKind::DoWhile { body, cond }))
            }
            TokKind::Kw(Keyword::For) => {
                self.bump();
                self.expect(Punct::LParen, "`(`")?;
                let init = if self.eat(Punct::Semi) {
                    None
                } else if self.starts_type() || self.at_kw(Keyword::Const) {
                    Some(ForInit::Decl(self.decl()?))
                } else {
                    let e = self.expr()?;
                    self.expect(Punct::Semi, "`;`")?;
                    Some(ForInit::Expr(e))
                };
                let cond = if self.at(Punct::Semi) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect(Punct::Semi, "`;`")?;
                let step = if self.at(Punct::RParen) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect(Punct::RParen, "`)`")?;
                let body = Box::new(self.stmt()?);
                Ok(mk(StmtKind::For {
                    init,
                    cond,
                    step,
                    body,
                }))
            }
            TokKind::Kw(Keyword::Switch) => {
                self.bump();
                let scrutinee = self.paren_cond()?;
                let sections = self.switch_body()?;
                Ok(mk(StmtKind::Switch {
                    scrutinee,
                    sections,
                }))
            }
            TokKind::Kw(Keyword::Break) => {
                self.bump();
                self.expect(Punct::Semi, "`;`")?;
                Ok(mk(StmtKind::Break))
            }
            TokKind::Kw(Keyword::Continue) => {
                self.bump();
                self.expect(Punct::Semi, "`;`")?;
                Ok(mk(StmtKind::Continue))
            }
            TokKind::Kw(Keyword::Return) => {
                self.bump();
                let value = if self.at(Punct::Semi) {
                    None
                } else {
                    Some(self.expr()?)
                };
                self.expect(Punct::Semi, "`;`")?;
                Ok(mk(StmtKind::Return(value)))
            }
            TokKind::Kw(Keyword::Else) => self.fail("a statement (`else` without `if`)"),
            _ => {
                let e = self.expr()?;
                self.expect(Punct::Semi, "`;`")?;
                Ok(mk(StmtKind::Expr(e)))
            }
        }
    }

    fn switch_body(&mut self) -> Res<Vec<SwitchSection>> {
        self.expect(Punct::LBrace, "`{`")?;
        self.enter()?;
        let mut sections: Vec<SwitchSection> = Vec::new();
        loop {
            if self.eat(Punct::RBrace) {
                break;
            }
            if matches!(self.peek().kind, TokKind::Eof) {
                return self.fail("`}`");
            }
            let lpos = self.pos();
            let label = if self.at_kw(Keyword::Case) {
                self.bump();
                let v = self.expr_no_comma()?;
                self.expect(Punct::Colon, "`:`")?;
                Some(CaseLabel {
                    pos: lpos,
                    value: Some(v),
                })
            } else if self.at_kw(Keyword::Default) {
                self.bump();
                self.expect(Punct::Colon, "`:`")?;
                Some(CaseLabel {
                    pos: lpos,
                    value: None,
                })
            } else {
                None
            };
            match label {
                Some(l) => match sections.last_mut() {
                    // Consecutive labels share a section.
                    Some(s) if s.stmts.is_empty() => s.labels.push(l),
                    _ => sections.push(SwitchSection {
                        labels: vec![l],
                        stmts: Vec::new(),
                    }),
                },
                None => {
                    let st = self.stmt()?;
                    match sections.last_mut() {
                        Some(s) => s.stmts.push(st),
                        None => {
                            return Err(CompileError::Parse {
                                pos: st.pos,
                                msg: "statement before the first `case` in switch".to_string(),
                            });
                        }
                    }
                }
            }
        }
        self.leave();
        Ok(sections)
    }

    // ---- expressions ----

    fn expr(&mut self) -> Res<Expr> {
        self.assignment()
    }

    fn expr_no_comma(&mut self) -> Res<Expr> {
        self.assignment()
    }

    fn assign_op(&self) -> Option<AssignOp> {
        let TokKind::Punct(p) = &self.peek().kind else {
            return None;
        };
        Some(match p {
            Punct::Assign => AssignOp::Assign,
            Punct::PlusAssign => AssignOp::Add,
            Punct::MinusAssign => AssignOp::Sub,
            Punct::StarAssign => AssignOp::Mul,
            Punct::SlashAssign => AssignOp::Div,
            Punct::PercentAssign => AssignOp::Mod,
            Punct::AmpAssign => AssignOp::And,
            Punct::PipeAssign => AssignOp::Or,
            Punct::CaretAssign => AssignOp::Xor,
            Punct::ShlAssign => AssignOp::Shl,
            Punct::ShrAssign => AssignOp::Shr,
            Punct::UShrAssign => AssignOp::UShr,
            _ => return None,
        })
    }

    fn assignment(&mut self) -> Res<Expr> {
        self.enter()?;
        let r = self.assignment_inner();
        self.leave();
        r
    }

    fn assignment_inner(&mut self) -> Res<Expr> {
        let lhs = self.ternary()?;
        let Some(op) = self.assign_op() else {
            return Ok(lhs);
        };
        let pos = self.pos();
        if !lhs.is_lvalue() {
            return Err(CompileError::Parse {
                pos,
                msg: "the left side of an assignment must be a variable or struct field"
                    .to_string(),
            });
        }
        self.bump();
        let value = self.assignment()?;
        Ok(Expr {
            pos,
            kind: ExprKind::Assign {
                op,
                target: Box::new(lhs),
                value: Box::new(value),
            },
        })
    }

    fn ternary(&mut self) -> Res<Expr> {
        let cond = self.binary(0)?;
        if !self.at(Punct::Question) {
            return Ok(cond);
        }
        let pos = self.pos();
        self.bump();
        let then_expr = self.assignment()?;
        self.expect(Punct::Colon, "`:`")?;
        // Right associative: `a ? b : c ? d : e`.
        self.enter()?;
        let else_expr = self.ternary();
        self.leave();
        Ok(Expr {
            pos,
            kind: ExprKind::Ternary {
                cond: Box::new(cond),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr?),
            },
        })
    }

    /// Binary operator and its level (0 loosest), if the next token is one.
    fn bin_op(&self) -> Option<(BinOp, u8)> {
        let TokKind::Punct(p) = &self.peek().kind else {
            return None;
        };
        Some(match p {
            Punct::OrOr => (BinOp::Or, 0),
            Punct::AndAnd => (BinOp::And, 1),
            Punct::Pipe => (BinOp::BitOr, 2),
            Punct::Caret => (BinOp::BitXor, 3),
            Punct::Amp => (BinOp::BitAnd, 4),
            Punct::EqEq => (BinOp::Eq, 5),
            Punct::NotEq => (BinOp::Ne, 5),
            Punct::Lt => (BinOp::Lt, 6),
            Punct::Gt => (BinOp::Gt, 6),
            Punct::Le => (BinOp::Le, 6),
            Punct::Ge => (BinOp::Ge, 6),
            Punct::Shl => (BinOp::Shl, 7),
            Punct::Shr => (BinOp::Shr, 7),
            Punct::UShr => (BinOp::UShr, 7),
            Punct::Plus => (BinOp::Add, 8),
            Punct::Minus => (BinOp::Sub, 8),
            Punct::Star => (BinOp::Mul, 9),
            Punct::Slash => (BinOp::Div, 9),
            Punct::Percent => (BinOp::Mod, 9),
            _ => return None,
        })
    }

    /// Precedence climbing over levels `min..=9`, all left associative.
    fn binary(&mut self, min: u8) -> Res<Expr> {
        let mut lhs = self.unary()?;
        let mut chain = 0usize;
        while let Some((op, level)) = self.bin_op() {
            if level < min {
                break;
            }
            chain += 1;
            if chain > MAX_CHAIN {
                return Err(CompileError::Limit(format!(
                    "{}: expression too long",
                    self.peek().pos
                )));
            }
            let pos = self.pos();
            self.bump();
            let rhs = self.binary(level + 1)?;
            lhs = Expr {
                pos,
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Res<Expr> {
        let pos = self.pos();
        let op = match &self.peek().kind {
            TokKind::Punct(Punct::Minus) => Some(UnOp::Neg),
            TokKind::Punct(Punct::Bang) => Some(UnOp::Not),
            TokKind::Punct(Punct::Tilde) => Some(UnOp::BitNot),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            self.enter()?;
            let operand = self.unary();
            self.leave();
            return Ok(Expr {
                pos,
                kind: ExprKind::Unary {
                    op,
                    operand: Box::new(operand?),
                },
            });
        }
        let incdec = match &self.peek().kind {
            TokKind::Punct(Punct::PlusPlus) => Some(IncDec::Inc),
            TokKind::Punct(Punct::MinusMinus) => Some(IncDec::Dec),
            _ => None,
        };
        if let Some(op) = incdec {
            self.bump();
            self.enter()?;
            let target = self.unary();
            self.leave();
            let target = target?;
            if !target.is_lvalue() {
                return Err(CompileError::Parse {
                    pos,
                    msg: "`++` / `--` needs a variable or struct field".to_string(),
                });
            }
            return Ok(Expr {
                pos,
                kind: ExprKind::IncDec {
                    op,
                    prefix: true,
                    target: Box::new(target),
                },
            });
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Res<Expr> {
        let mut e = self.primary()?;
        loop {
            if self.at(Punct::Dot) {
                let pos = self.pos();
                self.bump();
                let (field, _) = self.expect_ident("a field name")?;
                e = Expr {
                    pos,
                    kind: ExprKind::Field {
                        base: Box::new(e),
                        field,
                    },
                };
            } else if self.at(Punct::PlusPlus) || self.at(Punct::MinusMinus) {
                let op = if self.at(Punct::PlusPlus) {
                    IncDec::Inc
                } else {
                    IncDec::Dec
                };
                let pos = self.pos();
                if !e.is_lvalue() {
                    return Err(CompileError::Parse {
                        pos,
                        msg: "`++` / `--` needs a variable or struct field".to_string(),
                    });
                }
                self.bump();
                e = Expr {
                    pos,
                    kind: ExprKind::IncDec {
                        op,
                        prefix: false,
                        target: Box::new(e),
                    },
                };
            } else {
                return Ok(e);
            }
        }
    }

    fn primary(&mut self) -> Res<Expr> {
        let t = self.peek().clone();
        let pos = t.pos.clone();
        let mk = |kind| Expr {
            pos: pos.clone(),
            kind,
        };
        match t.kind {
            TokKind::Int(v) => {
                self.bump();
                Ok(mk(ExprKind::Int(v)))
            }
            TokKind::Float(v) => {
                self.bump();
                Ok(mk(ExprKind::Float(v)))
            }
            TokKind::Str(s) => {
                self.bump();
                Ok(mk(ExprKind::Str(s)))
            }
            TokKind::Ident(name) => {
                self.bump();
                if self.at(Punct::LParen) {
                    self.bump();
                    let mut args = Vec::new();
                    if !self.at(Punct::RParen) {
                        loop {
                            args.push(self.expr_no_comma()?);
                            if !self.eat(Punct::Comma) {
                                break;
                            }
                        }
                    }
                    self.expect(Punct::RParen, "`)`")?;
                    Ok(mk(ExprKind::Call { name, args }))
                } else {
                    Ok(mk(ExprKind::Ident(name)))
                }
            }
            TokKind::Punct(Punct::LParen) => {
                self.bump();
                let e = self.expr()?;
                self.expect(Punct::RParen, "`)`")?;
                Ok(e)
            }
            TokKind::Punct(Punct::LBracket) => {
                self.bump();
                let x = self.expr_no_comma()?;
                self.expect(Punct::Comma, "`,`")?;
                let y = self.expr_no_comma()?;
                self.expect(Punct::Comma, "`,`")?;
                let z = self.expr_no_comma()?;
                self.expect(Punct::RBracket, "`]`")?;
                Ok(mk(ExprKind::Vector(Box::new([x, y, z]))))
            }
            _ => self.fail("an expression"),
        }
    }
}
