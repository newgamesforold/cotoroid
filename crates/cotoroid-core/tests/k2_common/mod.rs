// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for tests of KotOR II's routines on the synthetic module:
//! the synthetic `nwscript.nss` with the routines of `plain_routines.rs`
//! declared last (so every other routine keeps its id; the shared file's
//! fingerprint is baked into the save fixtures and cannot gain them), and
//! scripts compiled against it.

#![allow(dead_code, unreachable_pub)]

use cotoroid_core::World;
use cotoroid_core::world_save::{RestoreContext, SaveInfo, restore_world, save_world};
use cotoroid_ncs::ActionRegistry;
use cotoroid_save::native::NativeSave;

use crate::scripts_common::{self, St, TestModule};

/// The synthetic `nwscript.nss` plus the declarations of the plain routines
/// (KotOR II prototypes) and the `GAME_DIFFICULTY_*` constants.
pub fn nss() -> Vec<u8> {
    let mut nss = scripts_common::NSS.to_vec();
    nss.extend_from_slice(
        b"
int GAME_DIFFICULTY_VERY_EASY   = 0;
int GAME_DIFFICULTY_EASY        = 1;
int GAME_DIFFICULTY_NORMAL      = 2;
int GAME_DIFFICULTY_CORE_RULES  = 3;
int GAME_DIFFICULTY_DIFFICULT   = 4;
object GetPartyLeader();
int GetIsPartyLeader(object oCharacter = OBJECT_SELF);
void IncrementGlobalNumber( string sIdentifier, int nAmount );
void DecrementGlobalNumber( string sIdentifier, int nAmount );
string GetModuleName();
int GetIsXBox();
int GetFeatAcquired( int nFeat, object oCreature=OBJECT_SELF );
int GetSpellAcquired( int nSpell, object oCreature=OBJECT_SELF );
void GrantFeat( int nFeat, object oCreature );
void GrantSpell( int nSpell, object oCreature );
int IsStealthed( object oCreature );
int IsRunning( object oCreature );
int HasLineOfSight( vector vSource, vector vTarget, object oSource = OBJECT_INVALID, object oTarget = OBJECT_INVALID );
int GetSkillRankBase(int nSkill, object oObject=OBJECT_SELF);
void AdjustCreatureSkills(object oObject, int nSkill, int nAmount);
void ModifyFortitudeSavingThrowBase(object aObject, int aModValue);
void ModifyReflexSavingThrowBase(object aObject, int aModValue);
void ModifyWillSavingThrowBase(object aObject, int aModValue);
float GetObjectPersonalSpace(object aObject);
vector GetRandomDestination( object oCreature, int rangeLimit );
int GetCombatActionsPending(object oCreature);
int GetIsPlayerMadeCharacter(object oidCharacter);
int GetGameDifficulty();
int GetItemHasItemProperty(object oItem, int nProperty);
void FaceObjectAwayFromObject( object oFacer, object oObjectToFaceAwayFrom );
void RemoveHeartbeat(object oPlaceable);
void SetFadeUntilScript();
object GetLastWeaponUsed(object oCreature);
void DisableHealthRegen(int nFlag=0);
int GetInfluence(int nNPC);
void SetInfluence(int nNPC, int nInfluence);
void ModifyInfluence(int nNPC, int nModifier);
void SuppressStatusSummaryEntry(int nNumEntries = 1);
void ForceHeartbeat(object oCreature);
void SetHealTarget(object oidHealer, object oidTarget);
object GetHealTarget(object oidHealer);
void ActionSwitchWeapons();
void SetCreatureAILevel(object oCreature, int nPriority);
void ResetCreatureAILevel(object oCreature);
void SetForceAlwaysUpdate(object oObject, int bEnable);
void CreatureFlourishWeapon(object oCreature);
void SetOrientOnClick(object oCreature, int nOrient);
void SetKeepStealthInDialog(int bStealthState);
void SetFakeCombatState(object oObject, int bEnable);
int AddAvailablePUPByTemplate(int nPUP, string sTemplate);
int AddAvailablePUPByObject(int nPUP, object oPuppet);
int AssignPUP(int nPUP, int nNPC);
object SpawnAvailablePUP(int nPUP, location lLocation);
int AddPartyPuppet(int nPUP, object oidCreature);
int RemoveNPCFromPartyToBase(int nNPC);
object GetPUPOwner(object oPUP=OBJECT_SELF);
int GetIsPuppet(object oPUP=OBJECT_SELF);
void ActionFollowOwner(float fRange=2.5);
void SavePUPByObject(int nPUP, object oPuppet);
int SWMG_GetSwoopUpgrade(int nSlot);
void ShowSwoopUpgradeScreen();
void SWMG_SetJumpSpeed(float fSpeed);
void SWMG_PlayerApplyForce(vector vForce);
vector SWMG_GetTrackPosition(object oFollower);
vector SWMG_SetFollowerPosition(vector vPos);
void SWMG_DestroyMiniGameObject(object oObject);
int GetSpellForcePointCost();
void SetBonusForcePoints(object oCreature, int nBonusFP);
void AddBonusForcePoints(object oCreature, int nBonusFP);
void GetBonusForcePoints(object oCreature);
int IsFormActive(object oCreature, int nFormID);
int GetSpellFormMask(int nSpellID);
int GetSpellBaseForcePointCost(int nSpellID);
void SetCurrentForm(object oCreature, int nFormID);
effect EffectForceBody(int nLevel);
void AdjustCreatureAttributes(object oObject, int nAttribute, int nAmount);
void SetForfeitConditions( int nForfeitFlags );
int GetLastForfeitViolation();
void SpawnMine( int nMineType, location lPoint, int nDetectDCBase, int nDisarmDCBase, object oCreator );
int GetOwnerDemolitionsSkill( object oObject );
void DetonateMine(object oMine);
void SetDisableTransit(int nFlag = FALSE);
void RemoveEffectByID( object oCreature, int nEffectID );
void RemoveEffectByExactMatch( object oCreature, effect eEffect);
int IsMeditating(object oCreature);
void DisableMap(int nFlag);
void SetInputClass(int nClass);
void ChangeObjectAppearance(object oObjectToChange, int nAppearance);
void PlayOverlayAnimation(object oTarget, int nAnimation);
void RebuildPartyTable();
void ActionForceFollowObject(object oFollow, float fFollowDistance=0.0f);
void SendMessageToPC(object oPlayer, string szMessage);
void SoundObjectSetPosition(object oSound, vector vPosition);
void YavinHackDoorClose(object oCreature);
void UnlockAllSongs();
void DisplayMessageBox(int nStrRef, string sIcon = \"\");
void DisplayDatapad(object oDatapad);
void EnableRendering(object oObject, int bEnable);
int ACTION_FOLLOW = 35;
",
    );
    nss
}

/// Scripts of a module are compiled against [`nss`], which the module carries.
pub trait K2Module {
    /// Makes the module carry [`nss`].
    fn with_k2_nss(&mut self) -> &mut Self;
    /// Adds a compiled script `name.ncs` (compiled against [`nss`]).
    fn k2_script(&mut self, name: &str, body: Vec<St>) -> &mut Self;
}

impl K2Module for TestModule {
    fn with_k2_nss(&mut self) -> &mut Self {
        self.file("nwscript.nss", nss())
    }

    fn k2_script(&mut self, name: &str, body: Vec<St>) -> &mut Self {
        let nss = nss();
        let reg = ActionRegistry::from_nss_bytes(&nss).expect("parses");
        self.file("nwscript.nss", nss);
        self.script_for(&reg, name, body)
    }
}

/// `w` after a save and a restore from its module's content.
pub fn saved(w: &World, m: &TestModule) -> World {
    let info = SaveInfo {
        profile: "synthetic".into(),
        origin: cotoroid_core::world_save::RunOrigin::tool("start content"),
        driver: None,
        mod_set: None,
    };
    let bytes = save_world(w, &info)
        .expect("saves")
        .to_bytes()
        .expect("writes");
    let save = NativeSave::parse(&bytes).expect("parses");
    let mut manager = m.manager();
    restore_world(
        &save,
        RestoreContext {
            manager: &mut manager,
            profile: "synthetic",
            talk: None,
            module_source: None,
        },
    )
    .expect("restores")
    .world
}
