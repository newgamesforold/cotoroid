// SPDX-License-Identifier: GPL-3.0-or-later
//
// The node set mirrors the AST of PyKotor's NSS compiler:
//   PyKotor `Libraries/PyKotor/src/pykotor/resource/formats/ncs/compiler/classes.py`
//   and `parser.py` (commit a1710587029c94d63d99897280b25eef4edee42f,
//   LGPL-3.0-or-later; Copyright the PyKotor contributors).
// Differences: owned enums instead of classes, one uniform `Expr` / `Stmt` wrapper
// carrying a `Pos`, `for`/`while`/`if` bodies are any statement, and compound
// assignment is one node with an `AssignOp` instead of eleven classes.
//! Abstract syntax tree of an NWScript source (KotOR I dialect).
//!
//! # Contract for the type checker and code generator
//!
//! * The tree is plain owned data (`Debug + Clone + PartialEq`); no `Rc`, no `RefCell`.
//! * Every [`Stmt`], [`Expr`], declaration and parameter carries a [`Pos`] (file and
//!   1-based line). Included files are already spliced in by the preprocessor, so the
//!   items of an include come first, in include order, followed by the main script's
//!   own items, in source order.
//! * Names are kept exactly as written (NWScript is case-sensitive). String literals are
//!   decoded to a Rust `String` in which every `char` is one source byte (Latin-1), so
//!   `s.chars().map(|c| c as u8)` gives the original bytes back. Escapes `\n \r \t \\ \"`
//!   are already resolved; any other `\x` is kept as the two characters `\` `x`.
//! * `OBJECT_SELF`, `OBJECT_INVALID`, `TRUE` and `FALSE` are **not** keywords: they are
//!   ordinary [`ExprKind::Ident`]s. The type checker resolves them from the engine
//!   constants (`nwscript.nss`) and must supply built-ins (`object` 0 / invalid, `int`
//!   1 / 0) when the engine file does not declare them.
//! * Parentheses are not represented; precedence is already in the tree shape.
//! * Unary minus is **not** folded into literals: `-5` is `Unary(Neg, Int(5))`. A decimal
//!   literal above `i32::MAX` (up to `u32::MAX`) wraps to a negative `i32` exactly like a
//!   hex literal, so `-2147483648` is `Unary(Neg, Int(i32::MIN))`; fold with
//!   `wrapping_neg`.
//! * A bare identifier used as a type (`Foo x;`) is [`Type::Struct`], same as `struct Foo x;`.
//! * An include is invisible here: only the resulting items remain.

use crate::Pos;

/// A whole compilation unit (the main script with its includes spliced in).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Program {
    pub items: Vec<Item>,
}

/// A top-level item.
#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A global variable or constant declaration (possibly several declarators).
    Var(VarDecl),
    /// `struct Name { ... };`
    Struct(StructDef),
    /// A function prototype (`body == None`) or definition.
    Function(Function),
}

/// A script-level type.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Type {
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
    ItemProperty,
    Action,
    /// A user struct, by name.
    Struct(String),
}

/// `[const] Type a [= init], b [= init];` at global or local scope.
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub pos: Pos,
    pub is_const: bool,
    pub ty: Type,
    /// At least one declarator.
    pub declarators: Vec<Declarator>,
}

/// One declared name of a [`VarDecl`].
#[derive(Debug, Clone, PartialEq)]
pub struct Declarator {
    pub pos: Pos,
    pub name: String,
    pub init: Option<Expr>,
}

/// `struct Name { Type field; ... };` (`int a, b;` inside is split into two fields).
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub pos: Pos,
    pub name: String,
    pub fields: Vec<Field>,
}

/// A struct member.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub pos: Pos,
    pub ty: Type,
    pub name: String,
}

/// A function prototype or definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    pub pos: Pos,
    pub ret: Type,
    pub name: String,
    pub params: Vec<Param>,
    /// `None` for a prototype (`int f(int a);`).
    pub body: Option<Block>,
}

/// A function parameter, with an optional default value (`int a = 5`).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub pos: Pos,
    pub ty: Type,
    /// `None` only in a prototype that omits the name (`void f(int);`).
    pub name: Option<String>,
    pub default: Option<Expr>,
}

/// `{ ... }` — a scope.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub pos: Pos,
    pub stmts: Vec<Stmt>,
}

/// A statement.
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    pub pos: Pos,
    pub kind: StmtKind,
}

/// The initialiser clause of a `for`.
#[derive(Debug, Clone, PartialEq)]
pub enum ForInit {
    Decl(VarDecl),
    Expr(Expr),
}

/// One `case X:` / `default:` label.
#[derive(Debug, Clone, PartialEq)]
pub struct CaseLabel {
    pub pos: Pos,
    /// `None` is `default:`.
    pub value: Option<Expr>,
}

/// A run of labels and the statements that follow them, up to the next label.
///
/// Execution falls through into the next section unless a `break` leaves the switch.
#[derive(Debug, Clone, PartialEq)]
pub struct SwitchSection {
    /// At least one label.
    pub labels: Vec<CaseLabel>,
    pub stmts: Vec<Stmt>,
}

/// Statement kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    /// `;`
    Empty,
    Block(Block),
    Decl(VarDecl),
    Expr(Expr),
    If {
        cond: Expr,
        then_branch: Box<Stmt>,
        /// `else if` is an `If` statement here.
        else_branch: Option<Box<Stmt>>,
    },
    While {
        cond: Expr,
        body: Box<Stmt>,
    },
    DoWhile {
        body: Box<Stmt>,
        cond: Expr,
    },
    For {
        init: Option<ForInit>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Box<Stmt>,
    },
    Switch {
        scrutinee: Expr,
        sections: Vec<SwitchSection>,
    },
    Break,
    Continue,
    Return(Option<Expr>),
}

/// An expression.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// The line of the leading token; for binary, assignment, ternary and postfix
    /// expressions, the line of the operator.
    pub pos: Pos,
    pub kind: ExprKind,
}

/// Prefix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    /// `-`
    Neg,
    /// `!`
    Not,
    /// `~`
    BitNot,
}

/// Binary operators (not assignment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Mul,
    Div,
    Mod,
    Add,
    Sub,
    Shl,
    /// `>>` (arithmetic)
    Shr,
    /// `>>>`
    UShr,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    BitAnd,
    BitXor,
    BitOr,
    /// `&&` (short-circuit)
    And,
    /// `||` (short-circuit)
    Or,
}

/// Assignment operators; `Assign` is plain `=`, the others are compound (`a op= b`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    UShr,
}

impl AssignOp {
    /// The binary operator of a compound assignment, `None` for plain `=`.
    #[must_use]
    pub fn binop(self) -> Option<BinOp> {
        Some(match self {
            Self::Assign => return None,
            Self::Add => BinOp::Add,
            Self::Sub => BinOp::Sub,
            Self::Mul => BinOp::Mul,
            Self::Div => BinOp::Div,
            Self::Mod => BinOp::Mod,
            Self::And => BinOp::BitAnd,
            Self::Or => BinOp::BitOr,
            Self::Xor => BinOp::BitXor,
            Self::Shl => BinOp::Shl,
            Self::Shr => BinOp::Shr,
            Self::UShr => BinOp::UShr,
        })
    }
}

/// `++` or `--`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IncDec {
    Inc,
    Dec,
}

/// Expression kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Int(i32),
    Float(f32),
    /// Latin-1 string, see the module docs.
    Str(String),
    /// `[x, y, z]`; the components are arbitrary expressions (usually literals, possibly
    /// negated).
    Vector(Box<[Expr; 3]>),
    /// A variable, constant, or one of `OBJECT_SELF` / `OBJECT_INVALID` / `TRUE` / `FALSE`.
    Ident(String),
    /// `name(args)`: a user function or an engine routine; sema tells which.
    Call {
        name: String,
        args: Vec<Expr>,
    },
    /// `base.field`: a struct member, or a vector component `x` / `y` / `z`.
    Field {
        base: Box<Expr>,
        field: String,
    },
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `target = value`, `target += value`, ... `target` is always an lvalue: an
    /// `Ident` or a `Field` chain rooted in an `Ident`. The expression's value is the
    /// assigned value.
    Assign {
        op: AssignOp,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    /// `++a`, `a++`, `--a`, `a--`; `target` is an lvalue as for `Assign`.
    IncDec {
        op: IncDec,
        prefix: bool,
        target: Box<Expr>,
    },
    /// `cond ? then : else`
    Ternary {
        cond: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
}

impl Expr {
    /// True if this is an lvalue (`Ident`, or `Field` chain over an lvalue).
    #[must_use]
    pub fn is_lvalue(&self) -> bool {
        match &self.kind {
            ExprKind::Ident(_) => true,
            ExprKind::Field { base, .. } => base.is_lvalue(),
            _ => false,
        }
    }
}
