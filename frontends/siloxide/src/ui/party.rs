// SPDX-License-Identifier: GPL-3.0-or-later
//! The party (`party_panel.gd`): who comes along when the core asks for it, and how each of them is to fight. Who is in
//! the party stands there, the leader in the bay; whoever is to be chosen from is a round face.

use std::collections::{BTreeMap, BTreeSet};

use cotoroid_protocol::{EntityId, PartySelectionView, PartyStance, PartyTactics};
use siloxide::prelude::*;

use super::bay::{self, Frame, GAP, Put, Side, Spot, around};
use super::figure::{Look, figure, is_ready, look_of, look_of_body};
use super::kit::{Curves, Ink, Looks, face, meter, share, u};
use super::theme::COLORS;
use super::{
    Page, Screens, backdrop, close_button, hud, open, page, people, section_title, with_play,
};
use crate::play::Play;

/// How someone can be told to fight, with what that means.
const STANCES: [(PartyStance, &str, &str); 4] = [
    (
        PartyStance::Balanced,
        "Balanced",
        "Attacks, heals and uses powers as needed.",
    ),
    (
        PartyStance::Aggressive,
        "Aggressive",
        "Spends Force freely, heals only below 25%, never retreats.",
    ),
    (
        PartyStance::Support,
        "Support",
        "Heals at 70%, buffs others first, favours holds.",
    ),
    (
        PartyStance::Conserve,
        "Conserve",
        "Keeps packs and stims for emergencies, spends Force only on holds.",
    ),
];
const NOT_SMART: &str = "Stances need Party tactics set to Smart (Settings).";

/// Who is chosen so far.
#[derive(Debug, Default)]
pub struct Picks {
    /// Which of the core's questions this is the answer to.
    serial: u64,
    chosen: BTreeSet<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Companion {
    npc: i32,
    name: String,
    portrait: Option<String>,
    is_forced: bool,
    is_selectable: bool,
    is_chosen: bool,
    /// Their body, if they stand in the area.
    entity: Option<EntityId>,
    stance: PartyStance,
}

fn companions(tree: &Tree) -> Option<(Vec<Companion>, PartySelectionView)> {
    let (play, screens) = (tree.resource::<Play>()?, tree.resource::<Screens>()?);
    let view = play.stepper.party_screen_view()?;
    let companions = view.slots.iter().map(|slot| {
        let name = play.stepper.companion_first_name(slot.npc);
        Companion {
            npc: slot.npc,
            name: name.unwrap_or_else(|| format!("Companion {}", slot.npc + 1)),
            portrait: portrait_of(play, slot.npc, slot.template.as_deref()),
            is_forced: slot.forced,
            is_selectable: slot.selectable,
            is_chosen: slot.forced || screens.picks.chosen.contains(&slot.npc),
            entity: slot.entity,
            stance: slot.stance,
        }
    });
    Some((companions.collect(), view))
}

/// The face of the companion in a place of the party's table, as dark as they have become. What they look like stands in
/// where this area does not have their template. The usual face is looked up once and kept.
fn portrait_of(play: &Play, npc: i32, template: Option<&str>) -> Option<String> {
    let looks = play.stepper.companion_body(npc).map(|(row, _)| row);
    let usual = play.portrait(template.map(str::to_owned), looks.unwrap_or(-1), false)?;
    let stage = play.stepper.companion_alignment(npc);
    let stage = stage.map_or(0, cotoroid_core::alignment::dark_stage);
    let dark = play.audio.dark_looks().portrait(&usual, stage);
    Some(dark.map(str::to_owned).unwrap_or(usual))
}

fn is_smart(tree: &Tree) -> bool {
    tree.resource::<Play>()
        .is_some_and(|play| play.stepper.party_tactics() == PartyTactics::Smart)
}

/// Whose stance it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    Member(EntityId),
    /// A place at the table of the party, there or not.
    Slot(i32),
}

/// How someone is told to fight: what the buttons are for, the buttons, and what the chosen one means. Everything is in the
/// middle where `is_centered`, and otherwise at the left.
fn stances(
    whose: Whose,
    now: PartyStance,
    is_smart: bool,
    is_centered: bool,
    is_tight: bool,
) -> Element<Column> {
    let wide = u(if is_tight { 12.2 } else { 15.0 });
    let buttons = STANCES.map(|(stance, word, about)| {
        button(word)
            .style("SmallButton")
            .toggle()
            .on_if(stance == now)
            .disabled(!is_smart)
            .tooltip(&format!("{word}: {about}"))
            .expand_x()
            .on_press(move |tree, _| {
                with_play(tree, |play| match whose {
                    Whose::Member(id) => _ = play.stepper.set_party_stance(id, stance),
                    Whose::Slot(npc) => _ = play.stepper.set_slot_stance(npc, stance),
                });
            })
    });
    let side = if is_centered {
        Align::Center
    } else {
        Align::Start
    };
    let about = if is_smart {
        let own = STANCES.iter().find(|(stance, ..)| *stance == now);
        label(own.map_or("", |(_, _, about)| about)).style("Faint")
    } else {
        label(NOT_SMART).style("SmallError")
    };
    let all = column()
        .gap(u(0.3))
        .expand_x()
        .child(
            label("Behaviour in a fight")
                .style("Caption")
                .text_align(side),
        )
        .child(
            grid(2)
                .gap(u(0.3), u(0.25))
                .align_x(side)
                .min_width(wide)
                .children(buttons),
        );
    if is_tight {
        return all.gap(u(0.2));
    }
    all.child(
        about
            .wrap(Wrap::WordSmart)
            .max_lines(2)
            .text_align(side)
            .expand_x(),
    )
}

/// Take over whom the core proposes when it asks anew.
fn begin(tree: &mut Tree) {
    let asked = tree.resource::<Play>().map(|play| {
        (
            play.stepper.party_screen_serial(),
            play.stepper.party_screen_view(),
        )
    });
    if let (Some((serial, Some(view))), Some(screens)) = (asked, tree.resource_mut::<Screens>())
        && screens.picks.serial != serial
    {
        let chosen = view.slots.iter().filter(|slot| slot.chosen && !slot.forced);
        screens.picks = Picks {
            serial,
            chosen: chosen.map(|slot| slot.npc).collect(),
        };
    }
}

/// The page on which the core has one choose who comes along.
pub fn screen(tree: &mut Tree) -> Element<Plain> {
    begin(tree);
    let gathered = Gathered::of(tree);
    tree.insert_resource(gathered);
    let count = follow(
        |tree| {
            let (companions, view) = companions(tree)?;
            let count = companions.iter().filter(|one| one.is_chosen).count();
            Some((count, view.max_picks as usize))
        },
        |_, counts| {
            let (count, most) = counts.unwrap_or_default();
            let words = label(&format!("{count} / {most}"))
                .style("Name")
                .name("count");
            row()
                .gap(u(0.5))
                .align_y(Align::Center)
                .child(label("Chosen").style("Subheading").align_y(Align::Center))
                .child(if count > most {
                    words.ink(COLORS.worse)
                } else {
                    words
                })
        },
    );
    let (yours, others) = (yours_spot(), others_spot());
    let body = around()
        .put(
            &yours,
            yours.panel(
                "Sheet",
                people::pad(),
                follow(yours_shown, yours_panel).expand(),
            ),
        )
        .put(
            &others,
            others.panel("Sheet", people::pad(), others_panel()),
        );
    let beside = row().expand_x().child(spacer()).child(count);
    page::page("Party selection", beside, backdrop::plainly(), body)
        .name("party selection")
        .behavior(Gather)
}

/// What everyone looks like who is or can be in the party. A resource of the tree while one chooses.
#[derive(Debug, Default)]
struct Gathered {
    looks: BTreeMap<i32, Look>,
    /// Whoever comes along as the page opens. They are shown together, and not one after the other.
    first: BTreeSet<i32>,
    /// Who can be shown at once. Nobody is before all of the first can be.
    ready: BTreeSet<i32>,
}

/// The place at the table of the player, who has none.
const PLAYER: i32 = -1;

impl Gathered {
    fn of(tree: &Tree) -> Self {
        let (Some(play), Some((companions, _))) = (tree.resource::<Play>(), companions(tree))
        else {
            return Self::default();
        };
        let heads = cotoroid_frontend::creation::heads(&play.audio.manager);
        let looks = companions.iter().filter_map(|one| {
            // Whoever stands in the area is seen with what they hold.
            let here = one.entity.and_then(|id| look_of(play, id, None));
            let look = here.or_else(|| {
                let body = play.stepper.companion_figure(one.npc, &heads)?;
                Some(look_of_body(play, &body))
            });
            Some((one.npc, look?))
        });
        let player = play.stepper.player_id();
        let player = player.and_then(|id| look_of(play, id, None));
        Self {
            looks: looks.chain(player.map(|look| (PLAYER, look))).collect(),
            first: companions
                .iter()
                .filter(|one| one.is_chosen)
                .map(|one| one.npc)
                .chain([PLAYER])
                .collect(),
            ready: BTreeSet::new(),
        }
    }
}

/// Has the models of everyone read while the page is there.
#[derive(Debug)]
struct Gather;

impl Behavior for Gather {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        tree.with_resource::<Gathered, _>(|gathered, tree| {
            if gathered.ready.len() == gathered.looks.len() {
                return;
            }
            // Everyone is asked for, those who are to be seen before the others.
            let Gathered { looks, first, .. } = gathered;
            let (now, later): (Vec<_>, Vec<_>) =
                looks.iter().partition(|(npc, _)| first.contains(npc));
            let count = now.len();
            let order = now.into_iter().chain(later);
            let ready: Vec<(i32, bool)> = order
                .map(|(npc, look)| (*npc, is_ready(tree, look)))
                .collect();
            if ready.iter().take(count).all(|(_, is_ready)| *is_ready) {
                let ready = ready.into_iter().filter(|(_, is_ready)| *is_ready);
                gathered.ready = ready.map(|(npc, _)| npc).collect();
            }
        });
    }
}

/// Where the party is shown, and below it whom one chooses from. `is_top` says which.
fn half(is_top: bool) -> Spot {
    Spot::straight(move |frame| {
        let shares = if frame.is_tight() {
            [1.15, 1.0]
        } else {
            [24.6, 17.6]
        };
        let [top, bottom] = frame.part(&shares, usize::from(!is_top));
        Rect {
            min: Vec2::new(frame.left + frame.margin(), top),
            max: Vec2::new(frame.right - frame.margin(), bottom),
        }
    })
    .broad([is_top, is_top, !is_top, !is_top])
}

fn yours_spot() -> Spot {
    half(true)
}

fn others_spot() -> Spot {
    half(false)
}

/// Who is in the party, or will be, as it is chosen.
#[derive(Debug, Clone, PartialEq)]
struct Fighter {
    /// Their place at the table, or [`PLAYER`].
    npc: i32,
    /// The player can leave them behind.
    can_go: bool,
    name: String,
    whose: Whose,
    stance: PartyStance,
    portrait: Option<String>,
    curves: Option<Curves>,
    is_leader: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Yours {
    fighters: Vec<Fighter>,
    /// The places that nobody has yet.
    free: usize,
    is_forced: bool,
    is_smart: bool,
    is_tight: bool,
    /// Who of them can be shown.
    ready: BTreeSet<i32>,
}

fn curves_of(play: &Play, id: EntityId) -> Option<Curves> {
    let sheet = play.stepper.character_sheet(id)?;
    Some(Curves {
        vitality: share(sheet.hit_points, sheet.max_hit_points),
        force: (sheet.max_force_points > 0)
            .then(|| share(sheet.force_points, sheet.max_force_points)),
    })
}

fn yours_shown(tree: &Tree) -> Yours {
    let (Some((companions, view)), Some(play)) = (companions(tree), tree.resource::<Play>()) else {
        return Yours::default();
    };
    let members = play.stepper.party_members();
    let is_here = |id: EntityId| members.iter().any(|member| member.actor == id);
    let player = play.stepper.combat_status().into_iter();
    let player = player.filter(|row| row.player).filter_map(|row| {
        let index = row.entity?;
        let id = play.stepper.entity_id(index)?;
        Some(Fighter {
            npc: PLAYER,
            can_go: false,
            name: hud::name_of(play, id),
            whose: Whose::Member(id),
            stance: play.stepper.party_stance(id),
            portrait: hud::portrait(play, index),
            curves: curves_of(play, id),
            is_leader: row.leader,
        })
    });
    let chosen: Vec<_> = companions.iter().filter(|one| one.is_chosen).collect();
    let others = chosen.iter().map(|one| Fighter {
        npc: one.npc,
        can_go: !one.is_forced,
        name: one.name.clone(),
        whose: Whose::Slot(one.npc),
        stance: one.stance,
        portrait: one.portrait.clone(),
        curves: one
            .entity
            .filter(|id| is_here(*id))
            .and_then(|id| curves_of(play, id)),
        is_leader: false,
    });
    Yours {
        free: (view.max_picks as usize).saturating_sub(chosen.len()),
        fighters: player.chain(others).collect(),
        is_forced: !view.forced.is_empty(),
        is_smart: is_smart(tree),
        is_tight: Frame::of(tree.ui_size()).is_tight(),
        ready: tree
            .resource::<Gathered>()
            .map(|gathered| gathered.ready.clone())
            .unwrap_or_default(),
    }
}

/// Take a companion along, or leave them behind.
fn switch(tree: &mut Tree, npc: i32) {
    if let Some(screens) = tree.resource_mut::<Screens>()
        && !screens.picks.chosen.remove(&npc)
    {
        screens.picks.chosen.insert(npc);
    }
}

/// Someone who comes along: they themselves, and beside them their name, how they fight, and the way to leave them behind.
fn fighter(tree: &Tree, one: &Fighter, shown: &Yours) -> Element<Row> {
    let npc = one.npc;
    let has_look = tree
        .resource::<Gathered>()
        .is_some_and(|gathered| gathered.looks.contains_key(&npc));
    let wide = u(if shown.is_tight { 5.2 } else { 12.5 });
    let who: Child = if has_look && shown.ready.contains(&npc) {
        let own = figure(move |tree| tree.resource::<Gathered>()?.looks.get(&npc).cloned());
        people::closer(own)
            .name("figure")
            .min_size(wide, 0.0)
            .expand_y()
            .into()
    } else if has_look {
        // For the moment that it takes to read all of them.
        plain().min_size(wide, 0.0).untouchable().into()
    } else {
        let side = u(if shown.is_tight { 5.0 } else { 9.0 });
        let portrait = one.portrait.as_deref();
        let face = face(tree, &one.name, portrait, side, one.curves, false);
        center().min_size(wide, 0.0).child(face).into()
    };
    let what = match (one.npc == PLAYER, one.can_go, one.is_leader) {
        (_, _, true) => "Leads the party",
        (true, ..) => "Always comes along",
        (_, false, _) => "Has to come along",
        _ => "Comes along",
    };
    let mut words = column()
        .gap(u(if shown.is_tight { 0.2 } else { 0.6 }))
        .expand_x()
        .align_y(Align::Center)
        .child(
            label(&one.name)
                .style(if shown.is_tight { "Item" } else { "Heading" })
                .shrink_to(0.6)
                .ellipsis(),
        );
    if !shown.is_tight {
        words = words.child(label(what).style("Second"));
    }
    words = words.child(stances(
        one.whose,
        one.stance,
        shown.is_smart,
        false,
        shown.is_tight,
    ));
    if one.can_go {
        words = words.child(
            button("\u{2715}  Remove")
                .style("SmallButton")
                .name(&format!("remove {}", one.name))
                .label(&format!("Remove {}", one.name))
                .tooltip(&format!("Leave {} behind", one.name))
                .align_x(Align::Start)
                .on_press(move |tree, _| switch(tree, npc)),
        );
    }
    row().gap(u(0.5)).expand().child(who).child(words)
}

fn yours_panel(tree: &mut Tree, shown: &Yours) -> Element<Column> {
    let places = shown.fighters.len() + shown.free;
    let mut all = row().gap(u(0.6)).expand();
    let place = |content: Child| panel().style("Place").expand().stretch(1.0).child(content);
    for one in &shown.fighters {
        all = all.child(place(fighter(tree, one, shown).into()));
    }
    for _ in shown.fighters.len()..places {
        let words = column()
            .align_y(Align::Center)
            .expand()
            .child(
                label("Free place")
                    .style("Item")
                    .ink(COLORS.text_2)
                    .text_align(Align::Center),
            )
            .child(
                label("Choose a companion below")
                    .style("Faint")
                    .wrap(Wrap::WordSmart)
                    .text_align(Align::Center),
            );
        all = all.child(place(words.into()));
    }
    column().gap(u(0.4)).expand().child(all)
}

/// The faces of those whom one can choose from.
fn tiles() -> Element<Follow> {
    follow(
        |tree| {
            let companions = companions(tree).map(|(companions, _)| companions);
            (companions, Frame::of(tree.ui_size()).is_tight())
        },
        |tree, (companions, is_tight)| {
            let companions = companions.as_deref().unwrap_or_default();
            if companions.is_empty() {
                return Child::from(label("The party table is empty").style("Faint"));
            }
            let tiles: Vec<_> = companions
                .iter()
                .map(|one| companion(tree, one, *is_tight))
                .collect();
            let gap = u(if *is_tight { 0.3 } else { 0.4 });
            flow().gap(gap, gap).expand_x().children(tiles).into()
        },
    )
}

/// The note about who has to come, and the buttons that say that one has chosen.
fn decide() -> Element<Follow> {
    follow(
        |tree| companions(tree).map(|(_, view)| !view.forced.is_empty()),
        |_, is_forced| {
            let is_forced = is_forced.unwrap_or_default();
            let mut all = row().gap(u(0.6)).expand_x();
            all = if is_forced {
                all.child(note("Required companions stay in the party."))
            } else {
                all.child(spacer())
            };
            // The core does not take no for an answer while someone has to come.
            if !is_forced {
                all = all.child(button("Cancel").style("Choice").min_width(u(8.0)).on_press(
                    |tree, _| {
                        with_play(tree, |play| _ = play.stepper.cancel_party_selection());
                    },
                ));
            }
            all.child(
                button("Confirm")
                    .style("Primary")
                    .min_width(u(12.0))
                    .on_press(|tree, _| confirm(tree)),
            )
        },
    )
}

/// Whom one can choose from, and the buttons that say that one has.
fn others_panel() -> Element<Follow> {
    follow(
        |tree| Frame::of(tree.ui_size()).is_tight(),
        |_, is_tight| {
            let head = section_title("Companions");
            let list = scroll_down().name("companions").expand().child(tiles());
            let all = column().gap(u(0.5)).expand();
            // Where there is little room, the buttons stand beside the heading.
            if *is_tight {
                let head = row()
                    .expand_x()
                    .child(head.expand_x())
                    .child(decide().min_width(u(30.0)));
                all.child(head).child(list)
            } else {
                all.child(head).child(list).child(decide())
            }
        },
    )
    .expand()
}

fn note(text: &str) -> Element<Label> {
    label(text).style("Faint").wrap(Wrap::WordSmart).expand_x()
}

/// One who can be chosen: their face, their name and how it is with them.
fn companion(tree: &Tree, one: &Companion, is_tight: bool) -> Element<ButtonBox> {
    let (word, style, why) = if one.is_forced {
        ("Required", "SmallGold", "The story keeps them in the party")
    } else if !one.is_selectable {
        ("Unavailable", "Faint", "They cannot come along now")
    } else if one.is_chosen {
        ("Chosen", "SmallGold", "Press to leave them behind")
    } else {
        ("", "Caption", "Press to take them along")
    };
    let side = u(if is_tight { 3.8 } else { 6.0 });
    let portrait = one.portrait.as_deref();
    let picture = face(tree, &one.name, portrait, side, None, one.is_chosen);
    let words = |text: &str, style: &str| {
        label(text)
            .style(style)
            .shrink_to(0.6)
            .ellipsis()
            .text_align(Align::Center)
    };
    let faint = one.is_selectable || one.is_forced;
    let faint = Color::WHITE.with_alpha(if faint { 255 } else { 128 });
    let mut all = column()
        .untouchable()
        .tint(faint)
        .child(center().child(picture))
        .child(words(&one.name, "Strong"));
    // Where there is little room, the frame alone says it.
    if !is_tight {
        all = all.child(words(word, style));
    }
    let content = margin(u(if is_tight { 0.3 } else { 0.4 })).child(all);
    let looks = Looks {
        is_on: one.is_chosen,
        is_disabled: !one.is_selectable || one.is_forced,
    };
    let npc = one.npc;
    button_box(content)
        .style("Bare")
        .name(&one.name)
        .label(&one.name)
        .tooltip(why)
        .min_width(u(if is_tight { 5.5 } else { 8.4 }))
        .toggle()
        .on_if(one.is_chosen)
        .disabled(looks.is_disabled)
        .draw(move |_, _, painter| {
            let room = painter.rect();
            looks.draw(painter, room);
            Looks::focus(painter, room);
        })
        .on_press(move |tree, _| {
            switch(tree, npc);
        })
}

fn confirm(tree: &mut Tree) {
    let Some((companions, _)) = companions(tree) else {
        return;
    };
    let chosen = companions
        .iter()
        .filter(|one| one.is_chosen)
        .map(|one| one.npc)
        .collect();
    with_play(tree, |play| _ = play.stepper.choose_party(chosen));
}

/// One of those who are in the party now.
#[derive(Debug, Clone, PartialEq)]
struct Member {
    id: EntityId,
    name: String,
    portrait: Option<String>,
    level: u32,
    is_leader: bool,
    is_alive: bool,
    is_new: bool,
    health: [i32; 2],
    force: [i32; 2],
    stance: PartyStance,
}

fn members(tree: &Tree) -> Vec<Member> {
    let Some(play) = tree.resource::<Play>() else {
        return Vec::new();
    };
    let stepper = &play.stepper;
    let member = |row: &cotoroid_frontend::stepper::CombatRow| {
        let index = row.entity?;
        let id = stepper.entity_id(index)?;
        let sheet = stepper.character_sheet(id);
        Some(Member {
            id,
            name: hud::name_of(play, id),
            portrait: hud::portrait(play, index),
            level: sheet.as_ref().map_or(0, |sheet| sheet.level),
            is_new: sheet.is_some_and(|sheet| sheet.pending_level.is_some()),
            is_leader: row.leader,
            is_alive: row.alive,
            health: [row.hp, row.max_hp],
            force: [row.fp, row.max_fp],
            stance: stepper.party_stance(id),
        })
    };
    stepper.combat_status().iter().filter_map(member).collect()
}

/// The place of one of those who are not the leader, on either side of the bay.
fn side_spot(side: Side) -> Spot {
    let range = |frame: &Frame| Rect {
        min: Vec2::new(0.0, frame.top()),
        max: Vec2::new(0.0, frame.foot()),
    };
    match side {
        Side::Left => Spot::beside(side, move |frame| {
            let mut place = range(frame);
            place.min.x = frame.left + frame.margin();
            place
        })
        .broad([true, false, false, true]),
        Side::Right => Spot::beside(side, move |frame| {
            let mut place = range(frame);
            place.max.x = frame.right - frame.margin();
            place
        })
        .broad([false, true, true, false]),
    }
}

/// A part of the bay, from `range`, inside the curves.
fn in_bay(range: fn(&Frame) -> [f32; 2]) -> Spot {
    Spot::straight(move |frame| {
        let [top, bottom] = range(frame);
        let high = |y| frame.left_at(bay::EDGE, 0.0, y);
        let left = high(top).max(high(bottom)) + u(GAP);
        let middle = frame.middle().x;
        Rect {
            min: Vec2::new(left, top),
            max: Vec2::new(2.0 * middle - left, bottom),
        }
    })
}

/// How much of the bay the leader's name has at its head, and their stances at its foot.
fn head_room(frame: &Frame) -> f32 {
    u(if frame.is_tight() { 4.3 } else { 8.4 })
}

fn foot_room(frame: &Frame) -> f32 {
    u(if frame.is_tight() { 6.9 } else { 8.8 })
}

fn leader_head() -> Spot {
    in_bay(|frame| [frame.top() + people::pad(), frame.top() + head_room(frame)])
}

fn body_range(frame: &Frame) -> [f32; 2] {
    [
        frame.top() + head_room(frame),
        frame.foot() - foot_room(frame),
    ]
}

fn leader_body() -> Spot {
    in_bay(body_range)
}

fn leader_foot() -> Spot {
    in_bay(|frame| [frame.foot() - foot_room(frame), frame.foot() + u(0.4)])
}

/// Where someone is shown: the leader in the middle, or the first or second of the others beside them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Leader,
    Beside(usize),
}

fn at(tree: &Tree, place: Place) -> Option<Member> {
    let mut all = members(tree).into_iter();
    match place {
        Place::Leader => all.find(|member| member.is_leader),
        Place::Beside(nth) => all.filter(|member| !member.is_leader).nth(nth),
    }
}

/// The name and how they are. Pressing it leads to their sheet.
fn head(place: Place) -> Element<Follow> {
    follow(
        move |tree| {
            let frame = Frame::of(tree.ui_size());
            (at(tree, place), frame.is_tight())
        },
        move |_, (member, is_tight)| match member {
            Some(member) => head_of(member, *is_tight).into(),
            None => Child::from(
                label("No companion")
                    .style("Second")
                    .text_align(Align::Center),
            ),
        },
    )
}

fn head_of(member: &Member, is_tight: bool) -> Element<ButtonBox> {
    let in_middle = |text: &str, style: &str| {
        label(text)
            .style(style)
            .shrink_to(0.6)
            .ellipsis()
            .text_align(Align::Center)
    };
    let (more, style) = if member.is_new {
        ("level up waiting", "SmallGood")
    } else {
        ("view sheet", "Second")
    };
    let level = member.level;
    let level = if member.is_leader {
        format!("Leader, level {level}, {more} ›")
    } else {
        format!("Level {level}, {more} ›")
    };
    let mut words = column()
        .gap(u(0.15))
        .expand_x()
        .untouchable()
        .child(in_middle(
            &member.name,
            if is_tight { "Item" } else { "Person" },
        ))
        .child(in_middle(&level, style));
    if !is_tight {
        // What is left of both, each over its bar. Whoever has no Force has the one in the middle.
        let bar = |name: &str, [now, most]: [i32; 2], color: Color| {
            column()
                .gap(u(0.15))
                .min_width(u(8.4))
                .child(in_middle(&format!("{name} {now} / {most}"), "Faint"))
                .child(meter(share(now, most), color, u(0.35)))
        };
        let mut bars = row().gap(u(1.0)).align_x(Align::Center).child(bar(
            "Vitality",
            member.health,
            COLORS.vitality,
        ));
        if member.force[1] > 0 {
            bars = bars.child(bar("Force", member.force, COLORS.force));
        }
        words = words.child(plain().min_size(0.0, u(0.15))).child(bars);
    }
    let faint = Color::WHITE.with_alpha(if member.is_alive { 255 } else { 128 });
    let id = member.id;
    button_box(margin(u(0.2)).child(words).tint(faint))
        .style("Bare")
        .name(&member.name)
        .label(&member.name)
        .expand_x()
        .tooltip(&format!("View {}'s character sheet", member.name))
        .draw(|_, _, painter| {
            let room = painter.rect();
            if painter.is_hovered() {
                painter.canvas.fill_rect(room, COLORS.over);
            }
            Looks::focus(painter, room);
        })
        .on_press(move |tree, _| {
            if let Some(screens) = tree.resource_mut::<Screens>() {
                screens.member = Some(id);
            }
            open(tree, Some(Page::Character));
        })
}

/// Where the figure of someone beside the bay stands: as high as the leader's, so that all are drawn at one scale.
fn beside_body(side: Side) -> Spot {
    Spot::straight(move |frame| {
        let [top, bottom] = body_range(frame);
        let middle = frame.middle().y;
        let [from, to] = match side {
            Side::Left => [
                frame.left + frame.margin() + people::pad(),
                frame.left_at(bay::PANELS, 0.0, middle) - people::pad(),
            ],
            Side::Right => [
                frame.right_at(bay::PANELS, 0.0, middle) + people::pad(),
                frame.right - frame.margin() - people::pad(),
            ],
        };
        Rect {
            min: Vec2::new(from, top),
            max: Vec2::new(to, bottom),
        }
    })
}

/// Their body.
fn body_of(place: Place) -> Element<Follow> {
    follow(
        move |tree| at(tree, place).map(|member| member.id),
        |_, id| match *id {
            Some(id) => people::closer(figure(move |tree| {
                look_of(tree.resource::<Play>()?, id, None)
            }))
            .name("figure")
            .expand()
            .into(),
            None => Child::from(plain().untouchable()),
        },
    )
    .expand()
}

/// How they fight, or in a free place how one gets somebody into it. It is as high for everyone, so that all stand in one line.
fn told_to(place: Place) -> Element<Follow> {
    follow(
        move |tree| {
            let frame = Frame::of(tree.ui_size());
            let high = foot_room(&frame) - people::pad();
            (at(tree, place), is_smart(tree), frame.is_tight(), high)
        },
        move |_, (member, is_smart, is_tight, high)| {
            let all = match member {
                Some(member) => {
                    let whose = Whose::Member(member.id);
                    stances(whose, member.stance, *is_smart, true, *is_tight)
                }
                None => column().expand_x().child(note(
                    "Your party can be changed when the game offers a party selection, such as when leaving a base.",
                )),
            };
            all.min_size(0.0, *high)
        },
    )
}

/// The party as it is, for a look at each of them and at how they fight.
pub fn manage() -> Element<Plain> {
    let (head_at, body_at, foot_at) = (leader_head(), leader_body(), leader_foot());
    let mut body = around()
        .put(&head_at, head(Place::Leader))
        .put(&body_at, body_of(Place::Leader))
        .put(&foot_at, told_to(Place::Leader));
    for (nth, side) in [Side::Left, Side::Right].into_iter().enumerate() {
        let spot = side_spot(side);
        let place = Place::Beside(nth);
        let content = column()
            .gap(u(0.4))
            .expand()
            .child(head(place))
            .child(plain().expand().untouchable())
            .child(told_to(place));
        body = body
            .put(&spot, spot.panel("Sheet", people::pad(), content))
            .put(&beside_body(side), body_of(place));
    }
    let beside = row().expand_x().child(spacer()).child(close_button());
    let behind = backdrop::with_bay(|_| backdrop::Bay::EMPTY);
    page::page("Party", beside, behind, body).name("party")
}
