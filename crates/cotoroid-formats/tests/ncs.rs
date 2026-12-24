// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(clippy::unwrap_used)]

//! NCS tests over synthetic, hand-assembled scripts: every opcode/type pair,
//! malformed and truncated input, control flow, subroutine discovery, the
//! disassembler, and property tests (no panics, byte-exact round trips).

use cotoroid_formats::ncs::{
    ActionNames, FlowErrorKind, HEADER_LEN, MAX_NCS_SIZE, Ncs, NcsError, Opcode, OperandKind,
    Operands,
};
use proptest::collection::vec;
use proptest::prelude::*;

/// A representative operand set for an opcode.
fn sample_operands(op: Opcode, seed: i32) -> Operands {
    match op.operand_kind() {
        OperandKind::None => Operands::None,
        OperandKind::Stack => Operands::Stack {
            offset: -4 - seed,
            size: 4,
        },
        OperandKind::Int => Operands::Int(seed),
        OperandKind::Float => Operands::Float(0x3FC0_0000),
        OperandKind::Str => Operands::Str(b"abc\x00\xFF\"".to_vec()),
        OperandKind::Object => Operands::Object(seed),
        OperandKind::Action => Operands::Action {
            routine: 0x0123,
            arg_count: 2,
        },
        OperandKind::Size => Operands::Size(12),
        OperandKind::Offset => Operands::Offset(-8),
        // Distance 6: the next instruction when this one is 6 bytes long.
        OperandKind::Jump => Operands::Jump(6),
        OperandKind::Destruct => Operands::Destruct {
            size: 8,
            offset: -4,
            keep: 4,
        },
        OperandKind::StoreState => Operands::StoreState { bp: 8, sp: 12 },
        _ => Operands::None,
    }
}

fn all_ops_script() -> Ncs {
    Ncs::assemble(
        Opcode::ALL
            .iter()
            .enumerate()
            .map(|(i, &op)| (op, sample_operands(op, i as i32))),
    )
    .unwrap()
}

fn encode(ops: &[(Opcode, Operands)]) -> Vec<u8> {
    Ncs::assemble(ops.iter().cloned())
        .unwrap()
        .to_bytes()
        .unwrap()
}

#[test]
fn every_opcode_type_pair_round_trips_alone() {
    for &op in Opcode::ALL {
        let ncs = Ncs::assemble([(op, sample_operands(op, 7))]).unwrap();
        let bytes = ncs.to_bytes().unwrap();
        let (b, t) = op.bytes();
        assert_eq!(&bytes[..8], b"NCS V1.0");
        assert_eq!(bytes[8], 0x42);
        assert_eq!(
            u32::from_be_bytes(bytes[9..13].try_into().unwrap()) as usize,
            bytes.len()
        );
        assert_eq!(bytes[HEADER_LEN], b, "{op}");
        assert_eq!(bytes[HEADER_LEN + 1], t, "{op}");
        let parsed = Ncs::parse(&bytes).unwrap();
        assert_eq!(parsed, ncs, "{op}");
        assert_eq!(parsed.to_bytes().unwrap(), bytes, "{op}");
    }
}

#[test]
fn all_opcodes_in_one_script_round_trip() {
    let ncs = all_ops_script();
    let bytes = ncs.to_bytes().unwrap();
    let parsed = Ncs::parse(&bytes).unwrap();
    assert_eq!(parsed.instructions.len(), Opcode::ALL.len());
    assert_eq!(parsed, ncs);
    assert_eq!(parsed.to_bytes().unwrap(), bytes);
    // Offsets are consecutive.
    let mut at = HEADER_LEN as u32;
    for ins in &parsed.instructions {
        assert_eq!(ins.offset, at);
        at += ins.encoded_len() as u32;
    }
    assert_eq!(at as usize, bytes.len());
}

#[test]
fn operand_byte_layouts_are_big_endian() {
    let b = encode(&[(
        Opcode::CpDownSp,
        Operands::Stack {
            offset: -8,
            size: 0x0102,
        },
    )]);
    assert_eq!(&b[13..], &[0x01, 0x01, 0xFF, 0xFF, 0xFF, 0xF8, 0x01, 0x02]);

    let b = encode(&[(Opcode::ConstI, Operands::Int(0x0102_0304))]);
    assert_eq!(&b[13..], &[0x04, 0x03, 1, 2, 3, 4]);

    let b = encode(&[(Opcode::ConstS, Operands::Str(b"hi".to_vec()))]);
    assert_eq!(&b[13..], &[0x04, 0x05, 0, 2, b'h', b'i']);

    let b = encode(&[(
        Opcode::Action,
        Operands::Action {
            routine: 0x0102,
            arg_count: 3,
        },
    )]);
    assert_eq!(&b[13..], &[0x05, 0x00, 1, 2, 3]);

    let b = encode(&[(
        Opcode::Destruct,
        Operands::Destruct {
            size: 8,
            offset: -4,
            keep: 4,
        },
    )]);
    assert_eq!(&b[13..], &[0x21, 0x01, 0, 8, 0xFF, 0xFC, 0, 4]);

    let b = encode(&[(Opcode::StoreState, Operands::StoreState { bp: 1, sp: 2 })]);
    assert_eq!(&b[13..], &[0x2C, 0x10, 0, 0, 0, 1, 0, 0, 0, 2]);

    let b = encode(&[(Opcode::EqualTT, Operands::Size(0x0C))]);
    assert_eq!(&b[13..], &[0x0B, 0x24, 0, 12]);
}

#[test]
fn float_bits_are_preserved_including_nan() {
    for bits in [0u32, 0x8000_0000, 0x7FC0_0001, 0xFF80_0000, 0x3F80_0000] {
        let b = encode(&[(Opcode::ConstF, Operands::Float(bits))]);
        let parsed = Ncs::parse(&b).unwrap();
        assert_eq!(parsed.instructions[0].operands, Operands::Float(bits));
        assert_eq!(parsed.to_bytes().unwrap(), b);
    }
}

#[test]
fn empty_script_and_trailing_bytes() {
    let ncs = Ncs::assemble([]).unwrap();
    let bytes = ncs.to_bytes().unwrap();
    assert_eq!(bytes.len(), HEADER_LEN);
    assert_eq!(Ncs::parse(&bytes).unwrap(), ncs);

    let mut with_tail = encode(&[(Opcode::Retn, Operands::None)]);
    with_tail.extend_from_slice(&[0xDE, 0xAD]);
    let parsed = Ncs::parse(&with_tail).unwrap();
    assert_eq!(parsed.instructions.len(), 1);
    assert_eq!(parsed.trailing, vec![0xDE, 0xAD]);
    assert_eq!(parsed.to_bytes().unwrap(), with_tail);
}

#[test]
fn header_errors() {
    assert_eq!(Ncs::parse(b""), Err(NcsError::TruncatedHeader(0)));
    assert_eq!(
        Ncs::parse(b"NCS V1.0\x42\0\0"),
        Err(NcsError::TruncatedHeader(11))
    );
    let good = encode(&[(Opcode::Retn, Operands::None)]);

    let mut bad = good.clone();
    bad[0] = b'X';
    assert_eq!(Ncs::parse(&bad), Err(NcsError::BadSignature));

    let mut bad = good.clone();
    bad[5] = b'2';
    assert_eq!(
        Ncs::parse(&bad),
        Err(NcsError::UnsupportedVersion(*b"V2.0"))
    );

    let mut bad = good.clone();
    bad[8] = 0x41;
    assert_eq!(Ncs::parse(&bad), Err(NcsError::BadSizeMarker(0x41)));

    // Declared size beyond the input.
    let mut bad = good.clone();
    bad[9..13].copy_from_slice(&1000u32.to_be_bytes());
    assert!(matches!(
        Ncs::parse(&bad),
        Err(NcsError::BadDeclaredSize { declared: 1000, .. })
    ));
    // Declared size inside the header.
    let mut bad = good.clone();
    bad[9..13].copy_from_slice(&5u32.to_be_bytes());
    assert!(matches!(
        Ncs::parse(&bad),
        Err(NcsError::BadDeclaredSize { declared: 5, .. })
    ));

    let huge = vec![0u8; MAX_NCS_SIZE + 1];
    assert_eq!(Ncs::parse(&huge), Err(NcsError::TooLarge(MAX_NCS_SIZE + 1)));
}

#[test]
fn unknown_and_truncated_instructions_name_the_offset() {
    let mut b = encode(&[
        (Opcode::Retn, Operands::None),
        (Opcode::Retn, Operands::None),
    ]);
    // Replace the second RETN by an unknown pair.
    b[15] = 0x7E;
    b[16] = 0x01;
    assert_eq!(
        Ncs::parse(&b),
        Err(NcsError::UnknownOpcode {
            offset: 15,
            opcode: 0x7E,
            type_byte: 0x01
        })
    );
    // Known opcode byte with an impossible type byte.
    let mut b = encode(&[(Opcode::ConstI, Operands::Int(1))]);
    b[14] = 0x09;
    assert!(matches!(
        Ncs::parse(&b),
        Err(NcsError::UnknownOpcode {
            offset: 13,
            opcode: 0x04,
            type_byte: 0x09
        })
    ));

    // A lone byte at the end of the stream.
    let mut b = encode(&[(Opcode::Retn, Operands::None)]);
    b.push(0x20);
    let n = b.len() as u32;
    b[9..13].copy_from_slice(&n.to_be_bytes());
    assert_eq!(
        Ncs::parse(&b),
        Err(NcsError::TruncatedOpcode { offset: 15 })
    );

    // Every proper prefix of every instruction (with the declared size cut to
    // match) is a clean error, never a panic and never success.
    for &op in Opcode::ALL {
        let full = encode(&[(op, sample_operands(op, 3))]);
        for cut in (HEADER_LEN + 1)..full.len() {
            let mut b = full[..cut].to_vec();
            let n = cut as u32;
            b[9..13].copy_from_slice(&n.to_be_bytes());
            let err = Ncs::parse(&b).unwrap_err();
            assert!(
                matches!(
                    err,
                    NcsError::TruncatedOpcode { offset: 13 }
                        | NcsError::TruncatedInstruction { offset: 13, .. }
                ),
                "{op} cut at {cut}: {err:?}"
            );
        }
    }
}

#[test]
fn string_length_past_the_end_is_truncation() {
    let mut b = encode(&[(Opcode::ConstS, Operands::Str(b"abcd".to_vec()))]);
    b[15] = 0xFF; // length 0x00FF but only 4 bytes follow
    assert!(matches!(
        Ncs::parse(&b),
        Err(NcsError::TruncatedInstruction {
            opcode: Opcode::ConstS,
            ..
        })
    ));
}

#[test]
fn assembler_and_encoder_reject_bad_operands() {
    assert!(matches!(
        Ncs::assemble([(Opcode::ConstI, Operands::None)]),
        Err(NcsError::OperandMismatch {
            opcode: Opcode::ConstI,
            ..
        })
    ));
    assert!(matches!(
        Ncs::assemble([(Opcode::ConstS, Operands::Str(vec![0; 0x1_0000]))]),
        Err(NcsError::StringTooLong(0x1_0000))
    ));
    // The longest string fits.
    let ok = Ncs::assemble([(Opcode::ConstS, Operands::Str(vec![b'x'; 0xFFFF]))]).unwrap();
    assert_eq!(Ncs::parse(&ok.to_bytes().unwrap()).unwrap(), ok);

    // The encoder re-checks a hand-built (mutated) script.
    let mut ncs = Ncs::assemble([(Opcode::Retn, Operands::None)]).unwrap();
    ncs.instructions[0].operands = Operands::Int(1);
    assert!(matches!(
        ncs.to_bytes(),
        Err(NcsError::OperandMismatch { .. })
    ));
}

/// `main`-like layout: a JSR over a subroutine, a conditional and a loop.
fn control_flow_script() -> Ncs {
    use Opcode::*;
    // offsets (each instruction's size in comments)
    // 13  JSR  +12  -> 25            (6)
    // 19  RETN                       (2)
    // 21  RSADDI                     (2)   <- padding so 25 is not the next
    // 23  RETN                       (2)
    // 25  CONSTI 1                   (6)   <- sub (JSR target)
    // 31  JZ +8 -> 39                (6)
    // 37  JMP +6 -> 43               (6)
    // 43  ... see below
    Ncs::assemble([
        (Jsr, Operands::Jump(12)),
        (Retn, Operands::None),
        (RsAddI, Operands::None),
        (Retn, Operands::None),
        (ConstI, Operands::Int(1)),
        (Jz, Operands::Jump(12)),
        (Jmp, Operands::Jump(10)),
        (NotI, Operands::None),
        (Retn, Operands::None),
        (ConstI, Operands::Int(2)),
        (Retn, Operands::None),
    ])
    .unwrap()
}

#[test]
fn control_flow_ok_and_subroutines_found() {
    let ncs = control_flow_script();
    let offsets: Vec<u32> = ncs.instructions.iter().map(|i| i.offset).collect();
    assert_eq!(offsets, vec![13, 19, 21, 23, 25, 31, 37, 43, 45, 47, 53]);
    assert!(ncs.check_flow().is_empty(), "{:?}", ncs.check_flow());
    let subs = ncs.subroutines();
    assert_eq!(subs.len(), 2);
    assert_eq!(subs[0].entry, 13);
    assert!(subs[0].script_start && !subs[0].called);
    assert_eq!((subs[0].first, subs[0].count), (0, 4));
    assert_eq!(subs[1].entry, 25);
    assert!(subs[1].called && !subs[1].script_start);
    assert_eq!((subs[1].first, subs[1].count), (4, 7));
    assert_eq!(subs[1].end, ncs.end_offset());

    let blocks = ncs.basic_blocks();
    let starts: Vec<u32> = blocks.iter().map(|b| b.start).collect();
    // JSR ends block 0; RETN ends block at 19; RSADDI/RETN at 21; sub at 25
    // up to JZ; JMP; the target of JMP (43) and the target of JZ (37+..).
    assert!(starts.contains(&13) && starts.contains(&19) && starts.contains(&25));
    assert_eq!(
        blocks.iter().map(|b| b.count).sum::<usize>(),
        ncs.instructions.len()
    );
    // A JSR block continues with its fall-through only.
    assert_eq!(blocks[0].successors, vec![19]);
    // Blocks tile the script without gaps.
    let mut at = 13;
    for b in &blocks {
        assert_eq!(b.start, at);
        at = b.end;
    }
    assert_eq!(at, ncs.end_offset());
}

#[test]
fn bad_jump_targets_are_typed_errors() {
    use Opcode::*;
    // Three bad jumps: before the script, into the middle of an instruction,
    // and to the end offset (one past the last instruction).
    let ncs = Ncs::assemble([
        (Jmp, Operands::Jump(-100)), // 13 -> -87
        (Jz, Operands::Jump(8)),     // 19 -> 27: inside CONSTI at 25..31
        (ConstI, Operands::Int(0)),  // 25
        (Jnz, Operands::Jump(12)),   // 31 -> 43 == end
        (Jsr, Operands::Jump(-18)),  // 37 -> 19 ok
    ])
    .unwrap();
    assert_eq!(ncs.end_offset(), 43);
    let errs = ncs.check_flow();
    assert_eq!(errs.len(), 3, "{errs:?}");
    assert_eq!(errs[0].at, 13);
    assert_eq!(errs[0].kind, FlowErrorKind::OutsideScript);
    assert_eq!(errs[0].target, -87);
    assert_eq!(errs[1].at, 19);
    assert_eq!(errs[1].kind, FlowErrorKind::NotInstructionStart);
    assert_eq!(errs[1].target, 27);
    assert_eq!(errs[2].at, 31);
    assert_eq!(errs[2].kind, FlowErrorKind::OutsideScript);
    assert!(errs[0].to_string().contains("outside the script"));
    // A bad script still disassembles and splits into blocks.
    let text = ncs.disassemble(None);
    assert!(text.contains("<bad:-100>"));
    let _ = ncs.basic_blocks();
    let _ = ncs.subroutines();
}

#[test]
fn store_state_resume_point_is_a_subroutine_entry() {
    use Opcode::*;
    // 13 STORE_STATE (10) | 23 JMP +N (6) | 29 block ... RETN | after
    let ncs = Ncs::assemble([
        (StoreState, Operands::StoreState { bp: 0, sp: 0 }),
        (Jmp, Operands::Jump(14)),  // 23 -> 37
        (ConstI, Operands::Int(5)), // 29? (offset 29..35) -> see below
        (Retn, Operands::None),
        (Retn, Operands::None),
    ])
    .unwrap();
    // StoreState at 13 resumes at 13 + 16 = 29.
    let offsets: Vec<u32> = ncs.instructions.iter().map(|i| i.offset).collect();
    assert_eq!(offsets, vec![13, 23, 29, 35, 37]);
    assert!(ncs.check_flow().is_empty(), "{:?}", ncs.check_flow());
    let subs = ncs.subroutines();
    assert_eq!(subs.len(), 2);
    assert!(subs[1].stored_state && !subs[1].called);
    assert_eq!(subs[1].entry, 29);
}

struct Names;
impl ActionNames for Names {
    fn action_name(&self, id: u16) -> Option<&str> {
        (id == 7).then_some("DoThing")
    }
}

#[test]
fn disassembly_is_canonical() {
    use Opcode::*;
    let ncs = Ncs::assemble([
        (RsAddI, Operands::None),
        (ConstS, Operands::Str(b"a\"b\\c\x01\xE9".to_vec())),
        (ConstF, Operands::Float(1.5f32.to_bits())),
        (ConstF, Operands::Float(0x7FC0_0000)),
        (
            Action,
            Operands::Action {
                routine: 7,
                arg_count: 1,
            },
        ),
        (
            Action,
            Operands::Action {
                routine: 9,
                arg_count: 0,
            },
        ),
        (Jsr, Operands::Jump(6)),
        (Retn, Operands::None),
        (MovSp, Operands::Offset(-4)),
        (Retn, Operands::None),
    ])
    .unwrap();
    let expected = "; NCS V1.0 size=64 instructions=10 trailing=0
sub_0000000D:
  0000000D  RSADDI
  0000000F  CONSTS \"a\\\"b\\\\c\\x01\\xE9\"
  0000001A  CONSTF 1.5
  00000020  CONSTF float(0x7FC00000)
  00000026  ACTION 7 DoThing argc=1
  0000002B  ACTION 9 argc=0
  00000030  JSR sub_00000036
sub_00000036:
  00000036  RETN
  00000038  MOVSP -4
  0000003E  RETN
";
    let text = ncs.disassemble(Some(&Names));
    assert_eq!(text, expected);
    // Without names the id stays bare.
    assert!(ncs.disassemble(None).contains(
        "ACTION 7 argc=1
"
    ));
    // Deterministic.
    assert_eq!(text, ncs.disassemble(Some(&Names)));
}

#[test]
fn disassembly_resolves_labels() {
    let ncs = control_flow_script();
    let text = ncs.disassemble(None);
    assert!(
        text.contains(
            "sub_0000000D:
  0000000D  JSR sub_00000019
"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "sub_00000019:
  00000019  CONSTI 1
"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "  0000001F  JZ L_0000002B
"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "  00000025  JMP L_0000002F
"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "L_0000002B:
  0000002B  NOTI
"
        ),
        "{text}"
    );
}

#[test]
fn histogram_and_action_calls() {
    use Opcode::*;
    let ncs = Ncs::assemble([
        (ConstI, Operands::Int(1)),
        (ConstI, Operands::Int(2)),
        (
            Action,
            Operands::Action {
                routine: 3,
                arg_count: 2,
            },
        ),
        (
            Action,
            Operands::Action {
                routine: 3,
                arg_count: 0,
            },
        ),
        (Retn, Operands::None),
    ])
    .unwrap();
    let h = ncs.opcode_histogram();
    assert_eq!(h[&ConstI], 2);
    assert_eq!(h[&Action], 2);
    assert_eq!(h[&Retn], 1);
    assert_eq!(h.len(), 3);
    assert_eq!(ncs.action_calls().collect::<Vec<_>>(), vec![(3, 2), (3, 0)]);
}

// ---- property tests ---------------------------------------------------------

fn operands_for(op: Opcode) -> BoxedStrategy<Operands> {
    match op.operand_kind() {
        OperandKind::None => Just(Operands::None).boxed(),
        OperandKind::Stack => (any::<i32>(), any::<u16>())
            .prop_map(|(offset, size)| Operands::Stack { offset, size })
            .boxed(),
        OperandKind::Int => any::<i32>().prop_map(Operands::Int).boxed(),
        OperandKind::Float => any::<u32>().prop_map(Operands::Float).boxed(),
        OperandKind::Str => vec(any::<u8>(), 0..40).prop_map(Operands::Str).boxed(),
        OperandKind::Object => any::<i32>().prop_map(Operands::Object).boxed(),
        OperandKind::Action => (any::<u16>(), any::<u8>())
            .prop_map(|(routine, arg_count)| Operands::Action { routine, arg_count })
            .boxed(),
        OperandKind::Size => any::<u16>().prop_map(Operands::Size).boxed(),
        OperandKind::Offset => any::<i32>().prop_map(Operands::Offset).boxed(),
        OperandKind::Jump => any::<i32>().prop_map(Operands::Jump).boxed(),
        OperandKind::Destruct => (any::<u16>(), any::<i16>(), any::<u16>())
            .prop_map(|(size, offset, keep)| Operands::Destruct { size, offset, keep })
            .boxed(),
        OperandKind::StoreState => (any::<u32>(), any::<u32>())
            .prop_map(|(bp, sp)| Operands::StoreState { bp, sp })
            .boxed(),
        _ => Just(Operands::None).boxed(),
    }
}

fn instruction() -> impl Strategy<Value = (Opcode, Operands)> {
    prop::sample::select(Opcode::ALL.to_vec())
        .prop_flat_map(|op| operands_for(op).prop_map(move |o| (op, o)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn generated_scripts_round_trip_byte_exact(
        ops in vec(instruction(), 0..60),
        tail in vec(any::<u8>(), 0..4),
    ) {
        let mut ncs = Ncs::assemble(ops).unwrap();
        ncs.trailing = tail;
        let bytes = ncs.to_bytes().unwrap();
        let parsed = Ncs::parse(&bytes).unwrap();
        prop_assert_eq!(&parsed, &ncs);
        prop_assert_eq!(parsed.to_bytes().unwrap(), bytes);
        // The analyses never panic whatever the jump distances are.
        let _ = parsed.check_flow();
        let _ = parsed.subroutines();
        let _ = parsed.basic_blocks();
        let _ = parsed.disassemble(None);
    }

    #[test]
    fn arbitrary_bytes_never_panic(data in vec(any::<u8>(), 0..300)) {
        if let Ok(ncs) = Ncs::parse(&data) {
            let again = ncs.to_bytes().unwrap();
            prop_assert_eq!(again, data);
        }
    }

    #[test]
    fn arbitrary_bodies_behind_a_valid_header_never_panic(
        body in vec(any::<u8>(), 0..200),
        lie in any::<bool>(),
    ) {
        let mut bytes = b"NCS V1.0\x42".to_vec();
        let declared = if lie { 13 + body.len() as u32 / 2 } else { 13 + body.len() as u32 };
        bytes.extend_from_slice(&declared.to_be_bytes());
        bytes.extend_from_slice(&body);
        if let Ok(ncs) = Ncs::parse(&bytes) {
            prop_assert_eq!(ncs.to_bytes().unwrap(), bytes);
            let _ = ncs.check_flow();
            let _ = ncs.subroutines();
            let _ = ncs.basic_blocks();
            let _ = ncs.disassemble(None);
        }
    }

    #[test]
    fn mutated_valid_scripts_never_panic(
        ops in vec(instruction(), 1..30),
        edits in vec((any::<prop::sample::Index>(), any::<u8>()), 0..6),
        cut in proptest::option::of(any::<prop::sample::Index>()),
    ) {
        let mut bytes = Ncs::assemble(ops).unwrap().to_bytes().unwrap();
        for (i, b) in &edits {
            let at = i.index(bytes.len());
            bytes[at] = *b;
        }
        if let Some(c) = cut {
            bytes.truncate(c.index(bytes.len() + 1));
        }
        if let Ok(ncs) = Ncs::parse(&bytes) {
            prop_assert_eq!(ncs.to_bytes().unwrap(), bytes);
        }
    }
}
