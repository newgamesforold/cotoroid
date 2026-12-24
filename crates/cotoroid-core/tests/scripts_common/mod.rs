// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the script tests: a tiny statement compiler to NCS
//! (`Ncs::assemble`), and the synthetic module with scripts, hooks, a
//! synthetic `nwscript.nss` and a `globalcat.2da`. Nothing here comes from
//! game content.

#![allow(dead_code, unreachable_pub)]

use std::collections::BTreeMap;
use std::sync::Arc;

use cotoroid_core::script::{ScriptConfig, ScriptMode};
use cotoroid_core::synthetic::{self, SYNTHETIC_AREA, SYNTHETIC_MODULE};
use cotoroid_core::{LoadOptions, LoadedModule, load_module_with};
use cotoroid_formats::gff::{Gff, ResRef as GffResRef, Value};
use cotoroid_formats::ncs::{Ncs, Opcode, Operands};
use cotoroid_formats::twoda::TwoDa;
use cotoroid_ncs::{ActionRegistry, NssType};
use cotoroid_resources::{
    MemoryProvider, ProviderKind, ResourceKey, ResourceManager, SharedProvider,
};

/// The synthetic declaration file.
pub const NSS: &[u8] = include_bytes!("../fixtures/synthetic_world.nss");

/// The registry of [`NSS`].
pub fn registry() -> ActionRegistry {
    ActionRegistry::from_nss_bytes(NSS).expect("synthetic nss parses")
}

/// An expression.
#[derive(Debug, Clone)]
pub enum E {
    /// `int` literal.
    I(i32),
    /// `float` literal.
    F(f32),
    /// `string` literal.
    S(String),
    /// `vector` literal `[x, y, z]` (three cells).
    V(f32, f32, f32),
    /// `OBJECT_SELF`.
    SelfObj,
    /// `OBJECT_INVALID`.
    Invalid,
    /// A local variable declared by [`St::Local`] (0 = first).
    Var(usize),
    /// `a == b` on ints.
    EqI(Box<E>, Box<E>),
    /// `a < b` on ints.
    LtI(Box<E>, Box<E>),
    /// `a + b` on strings.
    AddS(Box<E>, Box<E>),
    /// An engine routine call.
    Call(&'static str, Vec<E>),
    /// A deferred block (only as an `action` argument).
    Act(Vec<St>),
}

/// A statement.
#[derive(Debug, Clone)]
pub enum St {
    /// Evaluate and discard.
    Do(E),
    /// `if (c) { a } else { b }`.
    If(E, Vec<St>, Vec<St>),
    /// Declare a local initialised to the value (one cell).
    Local(E),
    /// Loop forever (for budget tests).
    Forever,
}

/// `name(args...)` as an expression.
pub fn call(name: &'static str, args: Vec<E>) -> E {
    E::Call(name, args)
}

/// `name(args...);`
pub fn d(name: &'static str, args: Vec<E>) -> St {
    St::Do(E::Call(name, args))
}

/// A string literal.
pub fn s(text: &str) -> E {
    E::S(text.to_owned())
}

/// `PrintString(text);`
pub fn print(text: &str) -> St {
    d("PrintString", vec![s(text)])
}

/// A deferred block.
pub fn act(body: Vec<St>) -> E {
    E::Act(body)
}

/// `GetObjectByTag(tag)`.
pub fn tag(t: &str) -> E {
    call("GetObjectByTag", vec![s(t)])
}

enum Item {
    Op(Opcode, Operands),
    Label(usize),
    To(Opcode, usize),
}

struct Compiler<'r> {
    reg: &'r ActionRegistry,
    items: Vec<Item>,
    labels: usize,
    /// Cells on the stack above the statement base.
    depth: usize,
    /// Locals declared so far (cells at the bottom of the frame).
    locals: usize,
}

fn cells(ty: NssType) -> usize {
    match ty {
        NssType::Void | NssType::Action => 0,
        NssType::Vector => 3,
        _ => 1,
    }
}

impl Compiler<'_> {
    fn op(&mut self, op: Opcode, operands: Operands) {
        self.items.push(Item::Op(op, operands));
    }

    fn label(&mut self) -> usize {
        self.labels += 1;
        self.labels
    }

    fn expr(&mut self, e: &E) -> usize {
        match e {
            E::I(v) => {
                self.op(Opcode::ConstI, Operands::Int(*v));
                self.depth += 1;
                1
            }
            E::F(v) => {
                self.op(Opcode::ConstF, Operands::Float(v.to_bits()));
                self.depth += 1;
                1
            }
            E::S(t) => {
                self.op(Opcode::ConstS, Operands::Str(t.as_bytes().to_vec()));
                self.depth += 1;
                1
            }
            E::V(x, y, z) => {
                for v in [x, y, z] {
                    self.op(Opcode::ConstF, Operands::Float(v.to_bits()));
                }
                self.depth += 3;
                3
            }
            E::SelfObj => {
                self.op(Opcode::ConstO, Operands::Object(0));
                self.depth += 1;
                1
            }
            E::Invalid => {
                self.op(Opcode::ConstO, Operands::Object(1));
                self.depth += 1;
                1
            }
            E::Var(k) => {
                let offset = -4 * i32::try_from(self.depth - k).expect("small");
                self.op(Opcode::CpTopSp, Operands::Stack { offset, size: 4 });
                self.depth += 1;
                1
            }
            E::EqI(a, b) => {
                self.expr(a);
                self.expr(b);
                self.op(Opcode::EqualII, Operands::None);
                self.depth -= 1;
                1
            }
            E::LtI(a, b) => {
                self.expr(a);
                self.expr(b);
                self.op(Opcode::LtII, Operands::None);
                self.depth -= 1;
                1
            }
            E::AddS(a, b) => {
                self.expr(a);
                self.expr(b);
                self.op(Opcode::AddSS, Operands::None);
                self.depth -= 1;
                1
            }
            E::Act(_) => panic!("a block is only allowed as an action argument"),
            E::Call(name, args) => {
                let r = self
                    .reg
                    .routine_by_name(name)
                    .unwrap_or_else(|| panic!("no routine {name}"))
                    .clone();
                assert!(args.len() <= r.params.len(), "{name}: too many arguments");
                let before = self.depth;
                // Last argument first; an action argument stores the state.
                for (i, a) in args.iter().enumerate().rev() {
                    if r.params[i].ty == NssType::Action {
                        let E::Act(body) = a else {
                            panic!("{name}: argument {i} must be a block")
                        };
                        self.block(body);
                    } else {
                        let n = self.expr(a);
                        assert_eq!(n, cells(r.params[i].ty), "{name}: argument {i} type");
                    }
                }
                let argc = u8::try_from(args.len()).expect("few args");
                self.op(
                    Opcode::Action,
                    Operands::Action {
                        routine: r.id,
                        arg_count: argc,
                    },
                );
                let ret = cells(r.ret);
                self.depth = before + ret;
                ret
            }
        }
    }

    fn block(&mut self, body: &[St]) {
        assert_eq!(
            self.depth, self.locals,
            "blocks are statement-level arguments"
        );
        let over = self.label();
        let sp = u32::try_from(4 * self.locals).expect("small");
        self.op(Opcode::StoreState, Operands::StoreState { bp: 0, sp });
        self.items.push(Item::To(Opcode::Jmp, over));
        // The block runs on a stack holding just the captured locals.
        let (depth, locals) = (self.depth, self.locals);
        self.depth = self.locals;
        for st in body {
            self.stmt(st);
        }
        self.op(Opcode::Retn, Operands::None);
        self.depth = depth;
        self.locals = locals;
        self.items.push(Item::Label(over));
    }

    fn stmt(&mut self, st: &St) {
        match st {
            St::Do(e) => {
                let n = self.expr(e);
                if n > 0 {
                    let off = -4 * i32::try_from(n).expect("small");
                    self.op(Opcode::MovSp, Operands::Offset(off));
                    self.depth -= n;
                }
            }
            St::If(c, a, b) => {
                let (els, end) = (self.label(), self.label());
                self.expr(c);
                self.items.push(Item::To(Opcode::Jz, els));
                self.depth -= 1;
                for x in a {
                    self.stmt(x);
                }
                self.items.push(Item::To(Opcode::Jmp, end));
                self.items.push(Item::Label(els));
                for x in b {
                    self.stmt(x);
                }
                self.items.push(Item::Label(end));
            }
            St::Local(e) => {
                assert_eq!(self.depth, self.locals, "locals are declared first");
                assert_eq!(self.expr(e), 1, "one-cell locals only");
                self.locals += 1;
            }
            St::Forever => {
                let top = self.label();
                self.items.push(Item::Label(top));
                self.op(Opcode::Nop, Operands::None);
                self.items.push(Item::To(Opcode::Jmp, top));
            }
        }
    }

    fn assemble(self) -> Vec<(Opcode, Operands)> {
        let mut at = BTreeMap::new();
        let mut offset = 13usize;
        for item in &self.items {
            match item {
                Item::Label(l) => {
                    at.insert(*l, offset);
                }
                Item::Op(_, o) => offset += 2 + o.encoded_len(),
                Item::To(..) => offset += 6,
            }
        }
        let mut out = Vec::new();
        let mut offset = 13usize;
        for item in self.items {
            match item {
                Item::Label(_) => {}
                Item::Op(op, o) => {
                    offset += 2 + o.encoded_len();
                    out.push((op, o));
                }
                Item::To(op, l) => {
                    let target = at[&l];
                    let dist = i32::try_from(target).expect("small script")
                        - i32::try_from(offset).expect("small script");
                    out.push((op, Operands::Jump(dist)));
                    offset += 6;
                }
            }
        }
        out
    }
}

/// Compiles statements to NCS bytes.
pub fn compile(body: &[St]) -> Vec<u8> {
    compile_for(&registry(), body)
}

/// Compiles `body` against the prototypes of `reg` (a synthetic
/// `nwscript.nss` of another shape than [`NSS`]).
pub fn compile_for(reg: &ActionRegistry, body: &[St]) -> Vec<u8> {
    let mut c = Compiler {
        reg,
        items: Vec::new(),
        labels: 0,
        depth: 0,
        locals: 0,
    };
    for st in body {
        c.stmt(st);
    }
    c.op(Opcode::Retn, Operands::None);
    let ops = c.assemble();
    Ncs::assemble(ops)
        .expect("assembles")
        .to_bytes()
        .expect("encodes")
}

/// Handles in the synthetic module (ADR-0010 order).
pub mod h {
    /// The player.
    pub const PLAYER: u32 = 0;
    /// The creature (`SYN_CREATURE`).
    pub const CREATURE: u32 = 1;
    /// The door (`SYN_DOOR`).
    pub const DOOR: u32 = 2;
    /// The first placeable (`SYN_PLC`).
    pub const PLC: u32 = 3;
    /// The second placeable (`SYN_PLC`).
    pub const PLC2: u32 = 4;
    /// The waypoint (`SYN_WP`).
    pub const WAYPOINT: u32 = 5;
    /// The trigger (`SYN_TRIG`).
    pub const TRIGGER: u32 = 6;
    /// The encounter (`SYN_ENC`).
    pub const ENCOUNTER: u32 = 8;
}

/// The synthetic module plus scripts.
#[derive(Debug, Clone)]
pub struct TestModule {
    files: BTreeMap<String, Vec<u8>>,
}

impl Default for TestModule {
    fn default() -> Self {
        Self::new()
    }
}

impl TestModule {
    /// The synthetic module with the synthetic `nwscript.nss` and a
    /// `globalcat.2da` declaring `syn_num` (number), `syn_flag` (boolean)
    /// and `syn_text` (string).
    pub fn new() -> Self {
        let mut files: BTreeMap<String, Vec<u8>> = synthetic::module_files().into_iter().collect();
        files.insert("nwscript.nss".into(), NSS.to_vec());
        let mut cat = TwoDa::new(vec!["name".into(), "type".into()]);
        for (n, t) in [
            ("syn_num", "Number"),
            ("syn_flag", "Boolean"),
            ("SYN_Text", "String"),
        ] {
            cat.push_row(vec![Some(n.into()), Some(t.into())]);
        }
        files.insert("globalcat.2da".into(), cat.to_binary().expect("2da"));
        Self { files }
    }

    /// Adds a compiled script `name.ncs`.
    pub fn script(&mut self, name: &str, body: Vec<St>) -> &mut Self {
        self.files.insert(format!("{name}.ncs"), compile(&body));
        self
    }

    /// Adds a compiled script `name.ncs`, compiled against `reg` instead of
    /// the synthetic registry.
    pub fn script_for(&mut self, reg: &ActionRegistry, name: &str, body: Vec<St>) -> &mut Self {
        self.files
            .insert(format!("{name}.ncs"), compile_for(reg, &body));
        self
    }

    /// Replaces (or adds) any file of the module, for example a model.
    pub fn file(&mut self, name: &str, bytes: Vec<u8>) -> &mut Self {
        self.files.insert(name.into(), bytes);
        self
    }

    /// Adds raw NCS bytes.
    pub fn raw_script(&mut self, name: &str, bytes: Vec<u8>) -> &mut Self {
        self.files.insert(format!("{name}.ncs"), bytes);
        self
    }

    /// Sets a `ResRef` field in the root of a GFF resource (a hook).
    pub fn hook(&mut self, file: &str, label: &str, script: &str) -> &mut Self {
        self.set(file, label, Value::ResRef(GffResRef::new(script)))
    }

    /// Sets (or adds) a root field of a GFF resource.
    pub fn set(&mut self, file: &str, label: &str, value: Value) -> &mut Self {
        let bytes = self.files.get(file).unwrap_or_else(|| panic!("no {file}"));
        let mut g = Gff::parse(bytes).expect("gff");
        if let Some(f) = g.root.fields.iter_mut().find(|f| f.label == label) {
            f.value = value;
        } else {
            g.root.push(label, value);
        }
        self.files
            .insert(file.into(), g.to_bytes().expect("gff bytes"));
        self
    }

    /// Every file of the module as `(name.ext, bytes)`, sorted by name.
    pub fn files(&self) -> Vec<(String, Vec<u8>)> {
        self.files
            .iter()
            .map(|(n, b)| (n.clone(), b.clone()))
            .collect()
    }

    /// The current bytes of a resource.
    pub fn current(&self, file: &str) -> Option<Vec<u8>> {
        self.files.get(file).cloned()
    }

    /// Removes a resource.
    pub fn remove(&mut self, file: &str) -> &mut Self {
        self.files.remove(file);
        self
    }

    /// Module-load hook (`Mod_OnModLoad`).
    pub fn on_module_load(&mut self, script: &str) -> &mut Self {
        self.hook("module.ifo", "Mod_OnModLoad", script)
    }

    /// The resource manager.
    pub fn manager(&self) -> ResourceManager {
        let mut p = MemoryProvider::new("synthetic", ProviderKind::Override);
        for (name, bytes) in &self.files {
            p.push(ResourceKey::parse(name).expect("key"), bytes.clone());
        }
        let mut layers: BTreeMap<ProviderKind, Vec<SharedProvider>> = BTreeMap::new();
        layers.insert(ProviderKind::Override, vec![Arc::new(p)]);
        ResourceManager::from_layers(layers).expect("stack")
    }

    /// Loads with the given mode and default budgets.
    pub fn load(&self, mode: ScriptMode) -> LoadedModule {
        self.load_with(ScriptConfig {
            mode,
            ..ScriptConfig::default()
        })
    }

    /// Loads with a script configuration.
    pub fn load_with(&self, scripts: ScriptConfig) -> LoadedModule {
        self.load_seeded(scripts, 0)
    }

    /// Loads with a script configuration and a world seed.
    pub fn load_seeded(&self, scripts: ScriptConfig, seed: u64) -> LoadedModule {
        load_module_with(
            &self.manager(),
            SYNTHETIC_MODULE,
            seed,
            &LoadOptions { scripts },
        )
        .expect("loads")
    }
}

/// The ARE file name.
pub fn are_file() -> String {
    format!("{SYNTHETIC_AREA}.are")
}
