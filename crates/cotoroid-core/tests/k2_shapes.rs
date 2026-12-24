// SPDX-License-Identifier: GPL-3.0-or-later

//! Routines that kept their name and took trailing parameters in KotOR II
//! (ADR-0064): one handler serves both prototypes, the registry of
//! the profile picks the shape, and the VM pops exactly the declared
//! parameters. Synthetic `nwscript.nss` text only.

use crate::scripts_common;

use std::collections::BTreeMap;

use cotoroid_core::script::{ScriptEngine, ScriptMode};
use cotoroid_ncs::ActionRegistry;
use scripts_common::{E, NSS, St, TestModule, call, d, print, s, tag};

/// The eleven routines whose KotOR II prototype is longer.
const ROUTINES: [&str; 11] = [
    "ActionStartConversation",
    "AdjustAlignment",
    "BarkString",
    "CreateItemOnObject",
    "DestroyObject",
    "GetIsInCombat",
    "MusicBackgroundChangeDay",
    "MusicBackgroundChangeNight",
    "PlayMovie",
    "ShowPartySelectionGUI",
    "ShowUpgradeScreen",
];

/// The declarations of [`ROUTINES`] in the KotOR II shape, by the start of
/// the KotOR I line they replace.
const K2_DECLARATIONS: [(&str, &str); 11] = [
    (
        "void ActionStartConversation(",
        "void ActionStartConversation(object oObjectToConverseWith, string sDialogResRef = \"\", int bPrivateConversation = FALSE, int nConversationType = CONVERSATION_TYPE_CINEMATIC, int bIgnoreStartRange = FALSE, string sNameObjectToIgnore1 = \"\", string sNameObjectToIgnore2 = \"\", string sNameObjectToIgnore3 = \"\", string sNameObjectToIgnore4 = \"\", string sNameObjectToIgnore5 = \"\", string sNameObjectToIgnore6 = \"\", int bUseLeader = FALSE, int nBarkX = -1, int nBarkY = -1, int bDontClearAllActions = 0);",
    ),
    (
        "void AdjustAlignment(",
        "void AdjustAlignment(object oSubject, int nAlignment, int nShift, int bDontModifyNPCs = FALSE);",
    ),
    (
        "void BarkString(",
        "void BarkString(object oCreature, int nStrRef, int nBarkX = -1, int nBarkY = -1);",
    ),
    (
        "object CreateItemOnObject(",
        "object CreateItemOnObject(string sItemTemplate, object oTarget = OBJECT_SELF, int nStackSize = 1, int nHideMessage = 0);",
    ),
    (
        "void DestroyObject(",
        "void DestroyObject(object oDestroy, float fDelay = 0.0, int bNoFade = FALSE, float fDelayUntilFade = 0.0, int nHideFeedback = 0);",
    ),
    (
        "int GetIsInCombat(",
        "int GetIsInCombat(object oCreature = OBJECT_SELF, int bOnlyCountReal = FALSE);",
    ),
    (
        "void MusicBackgroundChangeDay(",
        "void MusicBackgroundChangeDay(object oArea, int nTrack, int nStreamingMusic = FALSE);",
    ),
    (
        "void MusicBackgroundChangeNight(",
        "void MusicBackgroundChangeNight(object oArea, int nTrack, int nStreamingMusic = FALSE);",
    ),
    (
        "void PlayMovie(",
        "void PlayMovie(string sMovie, int nStreamingMusic = FALSE);",
    ),
    (
        "void ShowPartySelectionGUI(",
        "void ShowPartySelectionGUI(string sExitScript = \"\", int nForceNPC1 = -1, int nForceNPC2 = -1, int nAllowCancel = FALSE);",
    ),
    (
        "void ShowUpgradeScreen(",
        "void ShowUpgradeScreen(object oItem = OBJECT_INVALID, object oCharacter = OBJECT_INVALID, int nDisableItemCreation = FALSE, int nDisableUpgrade = FALSE, string sOverride2DA = \"\");",
    ),
];

/// The synthetic declaration file with the eleven declarations in the
/// KotOR II shape.
fn k2_nss() -> Vec<u8> {
    let text = String::from_utf8(NSS.to_vec()).expect("utf8");
    let mut replaced = 0;
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            match K2_DECLARATIONS
                .iter()
                .find(|(start, _)| line.starts_with(start))
            {
                Some((_, new)) => {
                    replaced += 1;
                    (*new).to_owned()
                }
                None => line.to_owned(),
            }
        })
        .collect();
    assert_eq!(replaced, ROUTINES.len(), "every declaration found once");
    lines.join("\n").into_bytes()
}

fn registry_of(nss: &[u8]) -> ActionRegistry {
    ActionRegistry::from_nss_bytes(nss).expect("parses")
}

fn param_count(reg: &ActionRegistry, name: &str) -> usize {
    reg.routine_by_name(name).expect(name).params.len()
}

#[test]
fn both_shapes_bind_every_one_of_the_eleven_to_the_cores_own_handler() {
    for (label, nss) in [("k1", NSS.to_vec()), ("k2", k2_nss())] {
        let engine = ScriptEngine::new(&nss, BTreeMap::new())
            .unwrap_or_else(|e| panic!("{label} shape refused: {e}"));
        assert!(!engine.bind_report().has_errors(), "{label}");
        for name in ROUTINES {
            let id = engine.registry().routine_by_name(name).expect(name).id;
            let (_, world_free) = engine
                .dispatch_handler(id)
                .unwrap_or_else(|| panic!("{label}: {name} unbound"));
            assert!(!world_free, "{label}: {name}");
        }
    }
    // The two files really differ in the declared parameter counts.
    let (k1, k2) = (registry_of(NSS), registry_of(&k2_nss()));
    for name in ROUTINES {
        assert!(param_count(&k2, name) > param_count(&k1, name), "{name}");
    }
}

#[test]
fn a_prototype_of_neither_game_is_still_refused() {
    let text = String::from_utf8(NSS.to_vec()).expect("utf8");
    let odd = text.replace(
        "void PlayMovie(string sMovie);",
        "void PlayMovie(string sMovie, float fOdd);",
    );
    assert_ne!(odd, text, "the declaration was found");
    assert!(ScriptEngine::new(odd.as_bytes(), BTreeMap::new()).is_err());
}

/// Calls of all eleven routines with every parameter of the shape, each
/// statement leaving the stack as it found it.
fn full_calls(k2: bool) -> Vec<St> {
    let creature = || tag("SYN_CREATURE");
    let mut v = Vec::new();
    let mut with = |name: &'static str, mut k1: Vec<E>, k2_extra: Vec<E>| {
        if k2 {
            k1.extend(k2_extra);
        }
        v.push(d(name, k1));
    };
    let strings = || (0..6).map(|_| s("")).collect::<Vec<_>>();
    let mut conv = vec![creature(), s(""), E::I(0), E::I(0), E::I(0)];
    conv.extend(strings());
    conv.push(E::I(0));
    with(
        "ActionStartConversation",
        conv,
        vec![E::I(-1), E::I(-1), E::I(0)],
    );
    with(
        "AdjustAlignment",
        vec![creature(), E::I(2), E::I(5)],
        vec![E::I(1)],
    );
    with(
        "BarkString",
        vec![creature(), E::I(1)],
        vec![E::I(3), E::I(4)],
    );
    with(
        "CreateItemOnObject",
        vec![s("x"), creature(), E::I(1)],
        vec![E::I(1)],
    );
    with("GetIsInCombat", vec![creature()], vec![E::I(1)]);
    with(
        "MusicBackgroundChangeDay",
        vec![E::Invalid, E::I(1)],
        vec![E::I(1)],
    );
    with(
        "MusicBackgroundChangeNight",
        vec![E::Invalid, E::I(1)],
        vec![E::I(1)],
    );
    with("PlayMovie", vec![s("m")], vec![E::I(1)]);
    with(
        "ShowPartySelectionGUI",
        vec![s(""), E::I(-1), E::I(-1)],
        vec![E::I(1)],
    );
    with(
        "ShowUpgradeScreen",
        vec![E::Invalid],
        vec![E::Invalid, E::I(1), E::I(1), s("")],
    );
    v
}

/// Runs `calls` between a local and a read of it: the local reads back
/// only when every call popped exactly its declared parameters.
fn balance_log(nss: &[u8], calls: Vec<St>) -> Vec<String> {
    let reg = registry_of(nss);
    let mut m = TestModule::new();
    m.file("nwscript.nss", nss.to_vec());
    let mut body = vec![St::Local(E::I(42))];
    body.extend(calls);
    body.push(St::Do(call(
        "PrintString",
        vec![call("IntToString", vec![E::Var(0)])],
    )));
    m.script_for(&reg, "t_load", body).on_module_load("t_load");
    let mut loaded = m.load(ScriptMode::Strict);
    for _ in 0..3 {
        loaded.world.step(&[]);
    }
    loaded
        .world
        .scripts()
        .expect("scripts on")
        .log
        .iter()
        .map(|(_, t)| t.clone())
        .collect()
}

#[test]
fn the_stack_stays_balanced_in_the_kotor_i_shape() {
    assert_eq!(balance_log(NSS, full_calls(false)), ["42"]);
}

#[test]
fn the_stack_stays_balanced_in_the_kotor_ii_shape_with_every_parameter() {
    assert_eq!(balance_log(&k2_nss(), full_calls(true)), ["42"]);
}

#[test]
fn the_kotor_ii_shape_balances_with_its_defaults_taken() {
    // The KotOR I argument lists against the KotOR II declarations: the
    // omitted trailing parameters come from the prototype's defaults.
    assert_eq!(balance_log(&k2_nss(), full_calls(false)), ["42"]);
}

#[test]
fn a_kotor_ii_destroy_object_acts_like_the_kotor_i_one() {
    for (nss, args) in [
        (NSS.to_vec(), vec![tag("SYN_CREATURE")]),
        (
            k2_nss(),
            vec![tag("SYN_CREATURE"), E::F(0.0), E::I(1), E::F(0.0), E::I(1)],
        ),
    ] {
        let reg = registry_of(&nss);
        let mut m = TestModule::new();
        m.file("nwscript.nss", nss);
        m.script_for(
            &reg,
            "t_load",
            vec![
                d("DestroyObject", args),
                d(
                    "DelayCommand",
                    vec![
                        E::F(1.0),
                        scripts_common::act(vec![St::If(
                            call("GetIsObjectValid", vec![tag("SYN_CREATURE")]),
                            vec![print("alive")],
                            vec![print("gone")],
                        )]),
                    ],
                ),
            ],
        )
        .on_module_load("t_load");
        let mut loaded = m.load(ScriptMode::Strict);
        for _ in 0..80 {
            loaded.world.step(&[]);
        }
        let log: Vec<String> = loaded
            .world
            .scripts()
            .expect("scripts on")
            .log
            .iter()
            .map(|(_, t)| t.clone())
            .collect();
        assert_eq!(log, ["gone"]);
    }
}

/// The last parameter asks that the player is not told
/// that the item came or went.
#[test]
fn a_kotor_ii_script_makes_and_destroys_an_item_quietly() {
    let quiet = |hide: i32| {
        let nss = k2_nss();
        let reg = registry_of(&nss);
        let mut m = crate::items_common::items_module();
        m.file("nwscript.nss", nss);
        let item = call(
            "CreateItemOnObject",
            vec![
                s("syn_medpac"),
                call("GetFirstPC", vec![]),
                E::I(2),
                E::I(hide),
            ],
        );
        m.script_for(
            &reg,
            "t_load",
            vec![d(
                "DelayCommand",
                vec![
                    E::F(0.5),
                    scripts_common::act(vec![d(
                        "DestroyObject",
                        vec![item, E::F(0.0), E::I(0), E::F(0.0), E::I(hide)],
                    )]),
                ],
            )],
        )
        .on_module_load("t_load");
        let mut loaded = m.load(ScriptMode::Strict);
        let mut told = Vec::new();
        for _ in 0..60 {
            for e in loaded.world.step(&[]).0 {
                if let cotoroid_protocol::CoreEvent::ItemNoticeHidden { units, gained, .. } = e {
                    told.push((units, gained));
                }
            }
        }
        told
    };
    assert_eq!(quiet(1), [(2, true), (2, false)]);
    assert!(quiet(0).is_empty());
}

/// The handlers the shared synthetic `nwscript.nss` does not declare, sorted:
/// the dialogue-parameter routines (`dialogue_params.rs`) and the plain
/// routines of `plain_routines.rs` (`k2_plain_routines.rs`).
const NOT_IN_THE_SYNTHETIC_FILE: [&str; 99] = [
    "ActionFollowOwner",
    "ActionForceFollowObject",
    "ActionSwitchWeapons",
    "AddAvailablePUPByObject",
    "AddAvailablePUPByTemplate",
    "AddBonusForcePoints",
    "AddPartyPuppet",
    "AdjustCreatureAttributes",
    "AdjustCreatureSkills",
    "AssignPUP",
    "ChangeObjectAppearance",
    "CreatureFlourishWeapon",
    "DecrementGlobalNumber",
    "DetonateMine",
    "DisableHealthRegen",
    "DisableMap",
    "DisplayDatapad",
    "DisplayMessageBox",
    "EnableRendering",
    "FaceObjectAwayFromObject",
    "ForceHeartbeat",
    "GetBonusForcePoints",
    "GetChemicalPieceValue",
    "GetChemicals",
    "GetCombatActionsPending",
    "GetFeatAcquired",
    "GetGameDifficulty",
    "GetHealTarget",
    "GetInfluence",
    "GetIsPartyLeader",
    "GetIsPlayerMadeCharacter",
    "GetIsPuppet",
    "GetIsXBox",
    "GetItemComponent",
    "GetItemComponentPieceValue",
    "GetItemHasItemProperty",
    "GetLastForfeitViolation",
    "GetLastWeaponUsed",
    "GetModuleName",
    "GetObjectPersonalSpace",
    "GetOwnerDemolitionsSkill",
    "GetPUPOwner",
    "GetPartyLeader",
    "GetRandomDestination",
    "GetScriptParameter",
    "GetScriptStringParameter",
    "GetSkillRankBase",
    "GetSpellAcquired",
    "GetSpellBaseForcePointCost",
    "GetSpellForcePointCost",
    "GetSpellFormMask",
    "GrantFeat",
    "GrantSpell",
    "HasLineOfSight",
    "IncrementGlobalNumber",
    "IsFormActive",
    "IsMeditating",
    "IsRunning",
    "IsStealthed",
    "ModifyFortitudeSavingThrowBase",
    "ModifyInfluence",
    "ModifyReflexSavingThrowBase",
    "ModifyWillSavingThrowBase",
    "PlayOverlayAnimation",
    "RebuildPartyTable",
    "RemoveEffectByExactMatch",
    "RemoveEffectByID",
    "RemoveHeartbeat",
    "RemoveNPCFromPartyToBase",
    "ResetCreatureAILevel",
    "SWMG_DestroyMiniGameObject",
    "SWMG_GetSwoopUpgrade",
    "SWMG_GetTrackPosition",
    "SWMG_PlayerApplyForce",
    "SWMG_SetFollowerPosition",
    "SWMG_SetJumpSpeed",
    "SavePUPByObject",
    "SendMessageToPC",
    "SetBonusForcePoints",
    "SetCreatureAILevel",
    "SetCurrentForm",
    "SetDisableTransit",
    "SetFadeUntilScript",
    "SetFakeCombatState",
    "SetForceAlwaysUpdate",
    "SetForfeitConditions",
    "SetHealTarget",
    "SetInfluence",
    "SetInputClass",
    "SetKeepStealthInDialog",
    "SetOrientOnClick",
    "ShowChemicalUpgradeScreen",
    "ShowSwoopUpgradeScreen",
    "SoundObjectSetPosition",
    "SpawnAvailablePUP",
    "SpawnMine",
    "SuppressStatusSummaryEntry",
    "UnlockAllSongs",
    "YavinHackDoorClose",
];

#[test]
fn the_synthetic_file_declares_every_handler() {
    // The synthetic file declares every routine of either game that has a
    // handler, so nothing is left over or absent against it: a handler named
    // after no routine at all (a misspelling) would show here.
    let engine = ScriptEngine::new(NSS, BTreeMap::new()).expect("binds");
    let report = engine.bind_report();
    assert!(report.extra.is_empty(), "{:?}", report.extra);
    // Except the routines of KotOR II's `nwscript.nss` (and four of KotOR I's)
    // that the synthetic file does not declare: its fingerprint is baked into
    // the save fixtures, so it cannot gain declarations; `dialogue_params.rs`
    // and `k2_plain_routines.rs` declare them themselves.
    let mut absent = report.absent.clone();
    absent.sort();
    assert_eq!(absent, NOT_IN_THE_SYNTHETIC_FILE, "{:?}", report.absent);
}

#[test]
fn a_routine_of_one_game_only_is_absent_not_refused_where_undeclared() {
    let text = String::from_utf8(NSS.to_vec()).expect("utf8");
    let without: String = text
        .lines()
        .filter(|l| !l.starts_with("void YavinHackCloseDoor("))
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(without.len(), text.len(), "the declaration was found");
    let engine = ScriptEngine::new(without.as_bytes(), BTreeMap::new())
        .unwrap_or_else(|e| panic!("refused: {e}"));
    let report = engine.bind_report();
    assert!(!report.has_errors());
    // (The routines of `NOT_IN_THE_SYNTHETIC_FILE` are undeclared in this file too.)
    assert!(report.absent.contains(&"YavinHackCloseDoor".to_owned()));
    assert_eq!(
        report.absent.len(),
        NOT_IN_THE_SYNTHETIC_FILE.len() + 1,
        "{:?}",
        report.absent
    );
    assert!(
        engine
            .registry()
            .routine_by_name("YavinHackCloseDoor")
            .is_none()
    );
}
