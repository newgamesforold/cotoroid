// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests for the VM: random instruction sequences and random bytes
//! never panic and always stop within the budget; runs and continuation
//! resumes are deterministic; continuations survive a serde round trip.

mod vm_common;

use cotoroid_formats::ncs::{HEADER_LEN, Ncs, Opcode, OperandKind, Operands};
use cotoroid_ncs::vm::{Continuation, Limits, Outcome, Program, StubHost, Vm};
use proptest::prelude::*;
use vm_common::*;

const BUDGET: u64 = 2_000;

fn small_limits() -> Limits {
    Limits {
        instruction_budget: BUDGET,
        max_stack_cells: 256,
        max_call_depth: 32,
        max_string_len: 256,
        max_string_bytes: 4_096,
    }
}

/// Mostly aligned, mostly small offsets, sometimes anything.
fn offset() -> impl Strategy<Value = i32> {
    prop_oneof![
        6 => (-16i32..=0).prop_map(|c| c * 4),
        1 => any::<i32>(),
    ]
}

fn operands(kind: OperandKind) -> BoxedStrategy<Operands> {
    match kind {
        OperandKind::Stack => (
            offset(),
            prop_oneof![4 => (0u16..=4).prop_map(|c| c * 4), 1 => any::<u16>()],
        )
            .prop_map(|(offset, size)| Operands::Stack { offset, size })
            .boxed(),
        OperandKind::Int => any::<i32>().prop_map(Operands::Int).boxed(),
        OperandKind::Float => any::<u32>().prop_map(Operands::Float).boxed(),
        OperandKind::Str => proptest::collection::vec(any::<u8>(), 0..8)
            .prop_map(Operands::Str)
            .boxed(),
        OperandKind::Object => prop_oneof![Just(0), Just(1), Just(-1), any::<i32>()]
            .prop_map(Operands::Object)
            .boxed(),
        OperandKind::Action => (0u16..20, 0u8..10)
            .prop_map(|(routine, arg_count)| Operands::Action { routine, arg_count })
            .boxed(),
        OperandKind::Size => prop_oneof![(0u16..=4).prop_map(|c| c * 4), any::<u16>()]
            .prop_map(Operands::Size)
            .boxed(),
        OperandKind::Offset => offset().prop_map(Operands::Offset).boxed(),
        OperandKind::Jump => prop_oneof![
            4 => (-12i32..=12).prop_map(|d| d * 2),
            1 => any::<i32>(),
        ]
        .prop_map(Operands::Jump)
        .boxed(),
        OperandKind::Destruct => (0u16..=16, -2i16..=4, 0u16..=8)
            .prop_map(|(s, o, k)| Operands::Destruct {
                size: s * 4,
                offset: o * 4,
                keep: k * 4,
            })
            .boxed(),
        OperandKind::StoreState => (0u32..=4, 0u32..=4)
            .prop_map(|(bp, sp)| Operands::StoreState {
                bp: bp * 4,
                sp: sp * 4,
            })
            .boxed(),
        _ => Just(Operands::None).boxed(),
    }
}

fn instruction() -> impl Strategy<Value = (Opcode, Operands)> {
    proptest::sample::select(Opcode::ALL)
        .prop_flat_map(|op| operands(op.operand_kind()).prop_map(move |operands| (op, operands)))
}

/// Runs `prog` with a stub host that follows continuations, and checks the
/// budget held for the top-level run and every followed run.
fn run_checked(prog: &Program) -> cotoroid_ncs::vm::RunReport {
    let reg = registry();
    let vm = Vm::new(&reg).with_limits(small_limits());
    let mut host = StubHost::following(vm, prog, 2, 8);
    let r = vm.run(prog, &ctx(), &mut host);
    assert!(r.instructions <= BUDGET);
    assert!(r.stack.len() <= 256);
    for f in host.followed() {
        assert!(f.instructions <= BUDGET);
    }
    r
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, .. ProptestConfig::default() })]

    #[test]
    fn random_instruction_sequences_never_panic(ops in proptest::collection::vec(instruction(), 0..40)) {
        let Ok(ncs) = Ncs::assemble(ops) else { return Ok(()); };
        let prog = Program::from_ncs("prop", ncs).unwrap();
        let a = run_checked(&prog);
        // Same program, same host, same result.
        let b = run_checked(&prog);
        prop_assert_eq!(a, b);
    }

    #[test]
    fn random_bytes_never_panic(body in proptest::collection::vec(any::<u8>(), 0..256)) {
        let mut bytes = Vec::with_capacity(HEADER_LEN + body.len());
        bytes.extend_from_slice(b"NCS V1.0");
        bytes.push(0x42);
        let size = u32::try_from(HEADER_LEN + body.len()).unwrap();
        bytes.extend_from_slice(&size.to_be_bytes());
        bytes.extend_from_slice(&body);
        if let Ok(prog) = Program::from_bytes("bytes", &bytes) {
            run_checked(&prog);
        }
    }

    #[test]
    fn resuming_a_continuation_is_deterministic(
        globals in proptest::collection::vec(any::<i32>(), 0..6),
        locals in proptest::collection::vec(any::<u32>(), 0..6),
        keep_g in 0usize..6,
        keep_l in 0usize..6,
    ) {
        let keep_g = keep_g.min(globals.len());
        let keep_l = keep_l.min(locals.len());
        // _global: push globals, SAVEBP, JSR main, ...; main pushes float
        // locals, STORE_STATE, JMP over; the block adds up what it can see.
        let mut items: Vec<vm_common::Item> = vec![
            to(Opcode::Jsr, "_global"),
            n(Opcode::Retn).into(),
            label("_global"),
        ];
        items.extend(globals.iter().map(|g| ci(*g).into()));
        items.extend([n(Opcode::SaveBp).into(), to(Opcode::Jsr, "main"), n(Opcode::Retn).into()]);
        items.push(label("main"));
        items.extend(locals.iter().map(|l| (Opcode::ConstF, Operands::Float(*l)).into()));
        items.push(store_state(u32::try_from(keep_g * 4).unwrap(), u32::try_from(keep_l * 4).unwrap()).into());
        items.push(to(Opcode::Jmp, "over"));
        // Block: copy the topmost global (if any) and the top local (if any).
        if keep_g > 0 {
            items.push(stack(Opcode::CpTopBp, -4, 4).into());
        }
        if keep_l > 0 {
            items.push(stack(Opcode::CpTopSp, if keep_g > 0 { -8 } else { -4 }, 4).into());
        }
        items.push(n(Opcode::Retn).into());
        items.push(label("over"));
        items.push(cf(0.5).into());
        items.push(action(rid::LATER, 2).into());
        items.push(n(Opcode::Retn).into());
        let prog = program(asm(items));
        let reg = registry();
        let vm = Vm::new(&reg).with_limits(small_limits());
        let mut host = StubHost::new();
        let r = vm.run(&prog, &ctx(), &mut host);
        prop_assert!(matches!(r.outcome, Outcome::Completed { .. }), "{:?}", r.outcome);
        prop_assert_eq!(host.continuations().len(), 1);
        let cont = host.continuations()[0].continuation.clone();
        prop_assert_eq!(cont.globals.len(), keep_g);
        prop_assert_eq!(cont.locals.len(), keep_l);
        let a = vm.resume(&prog, &cont, &cont.context, &mut StubHost::new());
        let b = vm.resume(&prog, &cont, &cont.context, &mut StubHost::new());
        prop_assert_eq!(&a, &b);
        prop_assert!(matches!(a.outcome, Outcome::Completed { .. }), "{:?}", a.outcome);
        // Stack after resume: globals ++ locals ++ what the block copied.
        prop_assert_eq!(&a.stack[..keep_g + keep_l], &[cont.globals.clone(), cont.locals.clone()].concat()[..]);
        let json = serde_json::to_string(&cont).unwrap();
        let back: Continuation = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(&back, &cont);
        let c = vm.resume(&prog, &back, &back.context, &mut StubHost::new());
        prop_assert_eq!(a, c);
    }
}

/// Writes a few synthetic programs as seeds for the `ncs_vm` fuzz target:
/// `COTOROID_FUZZ_SEEDS=<dir> cargo test -p cotoroid-ncs --test vm_props -- --ignored`.
#[test]
#[ignore = "writes fuzz seeds to the directory named by COTOROID_FUZZ_SEEDS"]
fn write_fuzz_seeds() {
    let Some(dir) = std::env::var_os("COTOROID_FUZZ_SEEDS") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let seeds: Vec<Vec<(Opcode, Operands)>> = vec![
        vec![ci(2), ci(3), n(Opcode::AddII)],
        vec![
            cs("a"),
            cs("b"),
            n(Opcode::AddSS),
            cs("ab"),
            n(Opcode::EqualSS),
        ],
        asm(vec![
            to(Opcode::Jsr, "g"),
            n(Opcode::Retn).into(),
            label("g"),
            ci(1).into(),
            n(Opcode::SaveBp).into(),
            to(Opcode::Jsr, "m"),
            n(Opcode::RestoreBp).into(),
            movsp(-4).into(),
            n(Opcode::Retn).into(),
            label("m"),
            ci(2).into(),
            store_state(4, 4).into(),
            to(Opcode::Jmp, "over"),
            stack(Opcode::CpTopBp, -4, 4).into(),
            stack(Opcode::CpTopSp, -8, 4).into(),
            action(rid::ADD, 2).into(),
            movsp(-4).into(),
            n(Opcode::Retn).into(),
            label("over"),
            cf(1.0).into(),
            action(rid::LATER, 2).into(),
            movsp(-4).into(),
            n(Opcode::Retn).into(),
        ]),
        vec![
            cf(1.0),
            cf(2.0),
            cf(3.0),
            cf(2.0),
            n(Opcode::MulVF),
            size(Opcode::EqualTT, 12),
        ],
        vec![
            ci(1),
            ci(2),
            ci(3),
            destruct(12, 4, 4),
            off(Opcode::IncISp, -4),
        ],
    ];
    for (i, ops) in seeds.into_iter().enumerate() {
        let bytes = Ncs::assemble(ops).unwrap().to_bytes().unwrap();
        std::fs::write(dir.join(format!("seed{i}.bin")), bytes).unwrap();
    }
}
