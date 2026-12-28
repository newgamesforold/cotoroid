// SPDX-License-Identifier: GPL-3.0-or-later

//! The dialogue invariants: link integrity, reachability, and whether every
//! script, talk-table string, voice-over and journal entry a conversation
//! names exists. See [`crate::report::INVARIANTS`] for the list.
//!
//! The checks work on whatever [`ResourceManager`] they are handed. The
//! caller sets the module first, so "resolves" means "resolves in the stack
//! the game would have while that module is loaded".

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use cotoroid_formats::dlg::{Dlg, DlgIssueKind, DlgPlace, ScriptRole, SoundRole};
use cotoroid_formats::jrl::{Jrl, JrlIssueKind};
use cotoroid_formats::tlk::TlkIndex;
use cotoroid_formats::wav::{HEADER_PREFIX_LEN, WavError, WavInfo};
use cotoroid_resources::{
    Located, ProviderKind, ResRef, ResourceKey, ResourceManager, ResourceType,
};

use crate::report::{
    DLG_LINKS_IN_RANGE, DLG_LINKS_KIND, DLG_NODES_REACHABLE, DLG_PARSE, DLG_QUEST_CATEGORY,
    DLG_QUEST_ENTRY, DLG_SCRIPTS_RESOLVE, DLG_SOUND_RESOLVE, DLG_STRREFS_RESOLVE, DLG_VO_DURATION,
    DLG_VO_RESOLVE, JRL_END_ENTRY, JRL_IDS_UNIQUE, JRL_PARSE, JRL_TAGS_UNIQUE, ScopeReport,
};

/// The resref of the one journal of KotOR I.
pub const JOURNAL_RESREF: &str = "global";

/// Which strrefs exist in a talk table.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TalkTable {
    with_text: Vec<bool>,
}

impl TalkTable {
    /// From the text flag of every entry, in strref order.
    #[must_use]
    pub fn from_text_flags(with_text: Vec<bool>) -> Self {
        Self { with_text }
    }

    /// From an indexed `dialog.tlk`.
    #[must_use]
    pub fn from_index(index: &TlkIndex) -> Self {
        Self {
            with_text: index.entries().iter().map(|e| e.has_text()).collect(),
        }
    }

    /// Number of strrefs.
    #[must_use]
    pub fn len(&self) -> usize {
        self.with_text.len()
    }

    /// True if the table has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.with_text.is_empty()
    }

    /// True if `strref` is inside the table.
    #[must_use]
    pub fn contains(&self, strref: u32) -> bool {
        usize::try_from(strref).is_ok_and(|i| i < self.with_text.len())
    }

    /// True if `strref` is inside the table and its entry carries text.
    #[must_use]
    pub fn has_text(&self, strref: u32) -> bool {
        usize::try_from(strref)
            .ok()
            .and_then(|i| self.with_text.get(i))
            .copied()
            .unwrap_or(false)
    }
}

/// What reading a WAV header gave.
#[derive(Debug, Clone, PartialEq, Eq)]
enum WavProbe {
    /// A duration in milliseconds.
    Duration(u64),
    /// The header parsed but yields no duration.
    NoDuration,
    /// The header could not be read or parsed (error text).
    Failed(String),
}

fn wav_probe(manager: &ResourceManager, located: &Located) -> WavProbe {
    let key = located.key;
    let Some(provider) = manager.providers().find(|p| p.id() == &located.provider) else {
        return WavProbe::Failed("provider vanished".to_owned());
    };
    let from_whole = || match provider.read(&key) {
        Ok(Some(bytes)) => match WavInfo::parse(&bytes) {
            Ok(info) => info
                .duration_ms()
                .map_or(WavProbe::NoDuration, WavProbe::Duration),
            Err(e) => WavProbe::Failed(e.to_string()),
        },
        Ok(None) => WavProbe::Failed("not readable".to_owned()),
        Err(e) => WavProbe::Failed(e.to_string()),
    };
    let Some(path) = provider.fs_path(&key) else {
        return from_whole();
    };
    // A loose file: read only the header, take the length from the file.
    let prefix = std::fs::File::open(&path).and_then(|f| {
        let len = f.metadata()?.len();
        let want = usize::try_from(len)
            .unwrap_or(usize::MAX)
            .min(HEADER_PREFIX_LEN);
        let mut buf = vec![0u8; want];
        f.take(want as u64).read_exact(&mut buf)?;
        Ok((buf, len))
    });
    match prefix {
        Ok((buf, len)) => match WavInfo::parse_prefix(&buf, len) {
            Ok(info) => info
                .duration_ms()
                .map_or(WavProbe::NoDuration, WavProbe::Duration),
            Err(WavError::NeedMoreData { .. }) => from_whole(),
            Err(e) => WavProbe::Failed(e.to_string()),
        },
        Err(e) => WavProbe::Failed(e.to_string()),
    }
}

/// A line fade out (`FadeType` 1 or 4).
fn is_line_fade_out(n: &cotoroid_formats::dlg::DlgNode) -> bool {
    matches!(n.fade_type, Some(1 | 4))
}

/// A blank entry with no fade of its own: no voice-over, sound or text, no
/// wait flags, no delay (`Delay` -1 or absent), `FadeType` 0 or absent.
fn is_blank_unfaded_entry(n: &cotoroid_formats::dlg::DlgNode) -> bool {
    let named = |r: &Option<cotoroid_formats::gff::ResRef>| {
        r.as_ref().is_some_and(|r| !r.as_str().is_empty())
    };
    let no_text = n
        .text
        .as_ref()
        .is_none_or(|t| t.strref.is_none() && t.substrings.iter().all(|s| s.text.is_empty()));
    !named(&n.vo_resref)
        && !named(&n.sound)
        && no_text
        && n.wait_flags.unwrap_or(0) == 0
        && n.delay.is_none_or(|d| d == 0xFFFF_FFFF)
        && n.fade_type.unwrap_or(0) == 0
}

/// Reach (counts only): links that lead from a line fade out
/// into a blank entry with `FadeType` 0, which clears the fade out.
/// `dlg.fade_out_reply_to_blank_entry`: the fade out is on the reply that
/// links to the entry. `dlg.fade_out_entry_via_reply_to_blank_entry`: the fade
/// out is on an entry whose reply (no fade of its own, which does not clear it)
/// links to the blank entry.
fn fade_out_into_blank_entries(rep: &mut ScopeReport, dlg: &Dlg) {
    let blank_targets = |reply: &cotoroid_formats::dlg::DlgNode| -> u64 {
        reply
            .entry_links
            .iter()
            .flatten()
            .filter(|l| {
                l.index
                    .and_then(|i| dlg.entries.get(i as usize))
                    .is_some_and(is_blank_unfaded_entry)
            })
            .count() as u64
    };
    let mut direct = 0;
    let mut via = 0;
    for reply in dlg.replies.iter().filter(|r| is_line_fade_out(r)) {
        direct += blank_targets(reply);
    }
    for entry in dlg.entries.iter().filter(|e| is_line_fade_out(e)) {
        for l in entry.reply_links.iter().flatten() {
            if let Some(reply) = l.index.and_then(|i| dlg.replies.get(i as usize))
                && reply.fade_type.unwrap_or(0) == 0
            {
                via += blank_targets(reply);
            }
        }
    }
    rep.count("dlg.fade_out_reply_to_blank_entry", direct);
    rep.count("dlg.fade_out_entry_via_reply_to_blank_entry", via);
}

/// The dialogue checker. Holds the things that do not depend on the module
/// (the talk table, the journal) and a cache of WAV header probes.
#[derive(Debug)]
pub struct Checker<'a> {
    talk: Option<&'a TalkTable>,
    journal: Option<&'a Jrl>,
    wav_cache: BTreeMap<(String, ResourceKey), WavProbe>,
}

/// A script role as a short word for examples.
fn role_word(role: ScriptRole) -> &'static str {
    match role {
        ScriptRole::EndConversation => "end script",
        ScriptRole::EndAbort => "abort script",
        ScriptRole::NodeAction => "action",
        ScriptRole::LinkCondition | ScriptRole::StartCondition => "condition",
        _ => "script",
    }
}

fn key_of(name: &str, restype: ResourceType) -> Option<ResourceKey> {
    ResRef::new(name)
        .ok()
        .map(|resref| ResourceKey::new(resref, restype))
}

impl<'a> Checker<'a> {
    /// A checker. Without a talk table the strref invariant is not checked;
    /// without a journal neither are the quest invariants (the skipped
    /// references are counted).
    #[must_use]
    pub fn new(talk: Option<&'a TalkTable>, journal: Option<&'a Jrl>) -> Self {
        Self {
            talk,
            journal,
            wav_cache: BTreeMap::new(),
        }
    }

    fn resolves(manager: &ResourceManager, key: Option<ResourceKey>) -> Option<Located> {
        manager.lookup(&key?).ok().flatten()
    }

    /// Check the conversations `dlgs` as they resolve in `manager`'s current
    /// stack. `scope` names the report (a module name, or `(global)`).
    pub fn check_scope(
        &mut self,
        manager: &ResourceManager,
        scope: &str,
        dlgs: &[ResourceKey],
    ) -> ScopeReport {
        let mut rep = ScopeReport::new(scope);
        let mut script_cache: BTreeMap<String, bool> = BTreeMap::new();
        let mut missing_scripts: BTreeSet<String> = BTreeSet::new();
        let mut vo_distinct: BTreeSet<ResourceKey> = BTreeSet::new();
        let mut vo_missing: BTreeSet<String> = BTreeSet::new();

        for key in dlgs {
            let name = key.resref.to_string();
            let resolved = match manager.resolve(key) {
                Ok(Some(r)) => r,
                Ok(None) => {
                    rep.record(DLG_PARSE, false, || format!("{name}: not found"));
                    continue;
                }
                Err(e) => {
                    rep.record(DLG_PARSE, false, || format!("{name}: read error ({e})"));
                    continue;
                }
            };
            let dlg = match Dlg::parse(&resolved.bytes) {
                Ok(d) => d,
                Err(e) => {
                    rep.record(DLG_PARSE, false, || format!("{name}: {e}"));
                    continue;
                }
            };
            rep.record(DLG_PARSE, true, String::new);
            rep.count("dlg.files", 1);
            // Which layer the copy that wins comes from (K1CP puts changed
            // conversations in the Override folder, ahead of the module).
            rep.count(winner_counter(resolved.kind), 1);
            rep.count("dlg.entries", dlg.entries.len() as u64);
            rep.count("dlg.replies", dlg.replies.len() as u64);
            // Legacy camera framing (`OldHitCheck`).
            if dlg.header.old_hit_check.is_some_and(|f| f != 0) {
                rep.count("dlg.old_hit_check", 1);
            }
            rep.count("dlg.starting_links", dlg.starting.len() as u64);
            // The two top-level hiding bytes (ADR-0018 amendment 4): counts only.
            let held = dlg.header.unequip_items.is_some_and(|b| b != 0);
            let head = dlg.header.unequip_h_item.is_some_and(|b| b != 0);
            rep.count("dlg.unequip_items", u64::from(held));
            rep.count("dlg.unequip_hitem", u64::from(head));
            rep.count("dlg.unequip_both", u64::from(held && head));

            self.check_graph(&mut rep, &name, &dlg);
            fade_out_into_blank_entries(&mut rep, &dlg);
            self.check_scripts(
                manager,
                &mut rep,
                &name,
                &dlg,
                &mut script_cache,
                &mut missing_scripts,
            );
            self.check_strrefs(&mut rep, &name, &dlg);
            self.check_sounds(
                manager,
                &mut rep,
                &name,
                &dlg,
                &mut vo_distinct,
                &mut vo_missing,
            );
            Self::check_voice_names(manager, &mut rep, &dlg);
            self.check_quests(&mut rep, &name, &dlg);
        }

        rep.count("dlg.scripts.distinct", script_cache.len() as u64);
        rep.count("dlg.scripts.missing_distinct", missing_scripts.len() as u64);
        rep.unresolved_scripts = missing_scripts;
        rep.count("dlg.vo.distinct", vo_distinct.len() as u64);
        rep.count("dlg.vo.missing_distinct", vo_missing.len() as u64);
        rep
    }

    fn check_graph(&self, rep: &mut ScopeReport, name: &str, dlg: &Dlg) {
        let v = dlg.validate();
        let bad_links = v.links_checked - v.links_in_range;
        let examples = v.issues.iter().filter_map(|i| match i.kind {
            DlgIssueKind::LinkOutOfRange { index, len } => {
                Some(format!("{name}: {} (index {index} of {len})", i.site))
            }
            DlgIssueKind::LinkWithoutIndex => Some(format!("{name}: {} (no index)", i.site)),
            _ => None,
        });
        rep.bulk(
            DLG_LINKS_IN_RANGE,
            v.links_checked as u64,
            bad_links as u64,
            examples,
        );
        let wrong = v.wrong_link_lists();
        let examples = v
            .issues
            .iter()
            .filter(|i| matches!(i.kind, DlgIssueKind::WrongLinkList))
            .map(|i| format!("{name}: {}", i.site));
        rep.bulk(
            DLG_LINKS_KIND,
            v.nodes_checked as u64,
            wrong as u64,
            examples,
        );
        let unreachable = v.unreachable_entries.len() + v.unreachable_replies.len();
        let examples = v
            .unreachable_entries
            .iter()
            .map(|i| format!("{name}: entry {i}"))
            .chain(
                v.unreachable_replies
                    .iter()
                    .map(|i| format!("{name}: reply {i}")),
            );
        rep.bulk(
            DLG_NODES_REACHABLE,
            (dlg.entries.len() + dlg.replies.len()) as u64,
            unreachable as u64,
            examples,
        );
        rep.count(
            "dlg.unreachable_entries",
            v.unreachable_entries.len() as u64,
        );
        rep.count(
            "dlg.unreachable_replies",
            v.unreachable_replies.len() as u64,
        );
        rep.count("dlg.back_edges", v.back_edges as u64);
        rep.count("dlg.empty_text_nodes", dlg.empty_text_nodes().len() as u64);
        rep.count("dlg.field_anomalies", dlg.anomalies().len() as u64);
    }

    fn check_scripts(
        &self,
        manager: &ResourceManager,
        rep: &mut ScopeReport,
        name: &str,
        dlg: &Dlg,
        cache: &mut BTreeMap<String, bool>,
        missing: &mut BTreeSet<String>,
    ) {
        for s in dlg.script_refs() {
            let script = s.resref.as_str();
            let found = *cache.entry(script.to_owned()).or_insert_with(|| {
                Self::resolves(manager, key_of(script, ResourceType::Ncs)).is_some()
            });
            if !found {
                missing.insert(script.to_owned());
            }
            rep.record(DLG_SCRIPTS_RESOLVE, found, || {
                format!("{name}: {} {} -> {script}", s.site, role_word(s.role))
            });
        }
    }

    fn check_strrefs(&self, rep: &mut ScopeReport, name: &str, dlg: &Dlg) {
        let refs = dlg.strref_refs();
        let Some(talk) = self.talk else {
            rep.count("dlg.strrefs.unchecked_no_talk_table", refs.len() as u64);
            return;
        };
        for r in refs {
            rep.record(DLG_STRREFS_RESOLVE, talk.contains(r.strref), || {
                format!(
                    "{name}: {} -> strref {} of {}",
                    r.site,
                    r.strref,
                    talk.len()
                )
            });
            if talk.contains(r.strref) && !talk.has_text(r.strref) {
                rep.count("dlg.strrefs.in_range_without_text", 1);
            }
        }
    }

    fn check_sounds(
        &mut self,
        manager: &ResourceManager,
        rep: &mut ScopeReport,
        name: &str,
        dlg: &Dlg,
        distinct: &mut BTreeSet<ResourceKey>,
        missing: &mut BTreeSet<String>,
    ) {
        for s in dlg.sound_refs() {
            let wav = s.resref.as_str();
            let located = ResourceType::AUDIO
                .into_iter()
                .find_map(|ty| Self::resolves(manager, key_of(wav, ty)));
            let (id, word) = match s.role {
                SoundRole::VoiceOver => (DLG_VO_RESOLVE, "voice-over"),
                _ => (DLG_SOUND_RESOLVE, "sound"),
            };
            rep.record(id, located.is_some(), || {
                format!("{name}: {} {word} -> {wav}", s.site)
            });
            if s.role == SoundRole::VoiceOver {
                // Entries are NPC lines, replies are player lines (unvoiced in
                // KotOR I): the split shows where the missing files are.
                let (refs, gone) = if s.site.place == DlgPlace::Entry {
                    ("dlg.vo.entry_refs", "dlg.vo.entry_missing")
                } else {
                    ("dlg.vo.reply_refs", "dlg.vo.reply_missing")
                };
                rep.count(refs, 1);
                if located.is_none() {
                    rep.count(gone, 1);
                }
            }
            let Some(located) = located else {
                if s.role == SoundRole::VoiceOver {
                    missing.insert(wav.to_owned());
                }
                continue;
            };
            if s.role != SoundRole::VoiceOver || !distinct.insert(located.key) {
                continue;
            }
            let cache_key = (located.provider.to_string(), located.key);
            let probe = self
                .wav_cache
                .entry(cache_key)
                .or_insert_with(|| wav_probe(manager, &located))
                .clone();
            match &probe {
                WavProbe::Duration(ms) => {
                    rep.record(DLG_VO_DURATION, true, String::new);
                    rep.vo_durations_ms.push(*ms);
                }
                WavProbe::NoDuration => rep.record(DLG_VO_DURATION, false, || {
                    format!("{name}: {} voice-over {wav} (no duration)", s.site)
                }),
                WavProbe::Failed(why) => rep.record(DLG_VO_DURATION, false, || {
                    format!("{name}: {} voice-over {wav} ({why})", s.site)
                }),
            }
        }
    }

    /// Reach (counts only): an entry adopts `Sound` when it is
    /// populated and `VO_ResRef` only when `Sound` is empty, and that one name
    /// serves both the LIP and the voice-over lookup. These count the entries
    /// whose two fields differ and the ones that lose a voice or a LIP to the
    /// rule.
    fn check_voice_names(manager: &ResourceManager, rep: &mut ScopeReport, dlg: &Dlg) {
        let name_of = |r: &Option<cotoroid_formats::gff::ResRef>| {
            r.as_ref()
                .map(|r| r.as_str().trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
        };
        let has = |name: &str, restype: ResourceType| {
            Self::resolves(manager, key_of(name, restype)).is_some()
        };
        for e in &dlg.entries {
            let (Some(sound), Some(vo)) = (name_of(&e.sound), name_of(&e.vo_resref)) else {
                continue;
            };
            if sound == vo {
                continue;
            }
            rep.count("dlg.voice.entries_sound_and_vo_differ", 1);
            let voiced = |name: &str| ResourceType::AUDIO.into_iter().any(|ty| has(name, ty));
            if !voiced(&sound) && voiced(&vo) {
                rep.count("dlg.voice.sound_without_wav_vo_has", 1);
            }
            if !has(&sound, ResourceType::Lip) && has(&vo, ResourceType::Lip) {
                rep.count("dlg.voice.sound_without_lip_vo_has", 1);
            }
        }
    }

    fn check_quests(&self, rep: &mut ScopeReport, name: &str, dlg: &Dlg) {
        let refs = dlg.quest_refs();
        let Some(journal) = self.journal else {
            rep.count("dlg.quest.unchecked_no_journal", refs.len() as u64);
            return;
        };
        for q in refs {
            let exact = journal.category(q.tag);
            let category = exact.or_else(|| journal.category_ignore_case(q.tag));
            if exact.is_none() && category.is_some() {
                rep.count("dlg.quest.matched_ignoring_case", 1);
            }
            rep.record(DLG_QUEST_CATEGORY, category.is_some(), || {
                format!("{name}: {} -> category {}", q.site, q.tag)
            });
            match (category, q.entry) {
                (Some(c), Some(id)) => rep.record(DLG_QUEST_ENTRY, c.entry(id).is_some(), || {
                    format!("{name}: {} -> {} entry {id}", q.site, q.tag)
                }),
                (_, None) => rep.count("dlg.quest.without_entry", 1),
                (None, Some(_)) => rep.count("dlg.quest.entry_unchecked_no_category", 1),
            }
        }
    }

    /// Check the journal: it resolves and parses, entry ids are unique per
    /// category, every category has an end entry and a unique tag.
    ///
    /// `resolved` is the result of resolving `global.jrl`: its bytes, or
    /// `None` if there is none.
    #[must_use]
    pub fn check_journal(resolved: Option<&[u8]>) -> (ScopeReport, Option<Jrl>) {
        let mut rep = ScopeReport::new("journal");
        let Some(bytes) = resolved else {
            rep.record(JRL_PARSE, false, || "global.jrl: not found".to_owned());
            return (rep, None);
        };
        let jrl = match Jrl::parse(bytes) {
            Ok(j) => j,
            Err(e) => {
                rep.record(JRL_PARSE, false, || format!("global.jrl: {e}"));
                return (rep, None);
            }
        };
        rep.record(JRL_PARSE, true, String::new);
        let v = jrl.validate();
        let n = v.categories_checked as u64;
        let bad_ids: BTreeSet<usize> = v
            .issues
            .iter()
            .filter(|i| {
                matches!(
                    i.kind,
                    JrlIssueKind::DuplicateEntryId | JrlIssueKind::EntryWithoutId
                )
            })
            .map(|i| i.site.category)
            .collect();
        rep.bulk(
            JRL_IDS_UNIQUE,
            n,
            bad_ids.len() as u64,
            bad_ids.iter().map(|c| format!("global.jrl: category {c}")),
        );
        let no_end = v
            .issues
            .iter()
            .filter(|i| matches!(i.kind, JrlIssueKind::NoEndEntry))
            .map(|i| format!("global.jrl: {}", i.site));
        let no_end_count = v.count(JrlIssueKind::NoEndEntry) as u64;
        rep.bulk(JRL_END_ENTRY, n, no_end_count, no_end);
        let bad_tags = v
            .issues
            .iter()
            .filter(|i| {
                matches!(
                    i.kind,
                    JrlIssueKind::CategoryWithoutTag | JrlIssueKind::DuplicateTag
                )
            })
            .map(|i| format!("global.jrl: {}", i.site));
        let bad_tag_count = (v.count(JrlIssueKind::CategoryWithoutTag)
            + v.count(JrlIssueKind::DuplicateTag)) as u64;
        rep.bulk(JRL_TAGS_UNIQUE, n, bad_tag_count, bad_tags);
        rep.count("jrl.categories", n);
        rep.count("jrl.entries", v.entries_checked as u64);
        rep.count("jrl.end_entries", {
            jrl.categories
                .iter()
                .flat_map(|c| &c.entries)
                .filter(|e| e.is_end())
                .count() as u64
        });
        (rep, Some(jrl))
    }
}

/// The counter that tallies conversations won by a layer.
fn winner_counter(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Override => "dlg.winner.override",
        ProviderKind::ModuleCapsule => "dlg.winner.module",
        ProviderKind::ModuleLips => "dlg.winner.module_lips",
        ProviderKind::GlobalLips => "dlg.winner.global_lips",
        ProviderKind::PatchErf => "dlg.winner.patch_erf",
        ProviderKind::GlobalRim => "dlg.winner.global_rim",
        ProviderKind::Chitin => "dlg.winner.chitin",
        _ => "dlg.winner.other",
    }
}
