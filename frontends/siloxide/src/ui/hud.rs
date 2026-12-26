// SPDX-License-Identifier: GPL-3.0-or-later
//! What is over the world while one plays: the party, whom one looks at, what one can do in a fight and what happened.

use cotoroid_frontend::stepper::Stepper;
use cotoroid_protocol::{
    AttackMode, CoreEvent, EntityId, EntityKind, ItemId, PresentationChange, QueueMode,
};
use siloxide::prelude::*;
use siloxide::tree::NodeId as Node;

use super::theme::{CYAN, DEEP, ERROR, HP, LINE, SIZE, draw_box};
use super::{Page, Shown, icons, open, shown, with_play};
use crate::area::View;
use crate::keys;
use crate::play::Play;

/// How much of the height each bar takes above and below a scene.
pub const BAR: f32 = 0.12;
/// How many of the last messages are shown over the world in a fight.
const LINES: usize = 6;
/// The slots of the action bar, one for each digit.
const SLOTS: usize = 10;
/// A line that someone calls out stays for this long, and longer for each letter.
const BARK: (f32, f32) = (1.0, 0.11);

/// What is called an object on the screen. Something without a name has none: its tag is not for players.
#[must_use]
pub fn name_at(stepper: &Stepper, index: usize) -> Option<String> {
    let id = stepper.entity_id(index)?;
    let sheet = stepper.character_sheet(id).and_then(|sheet| sheet.name);
    let name = sheet
        .filter(|name| !name.is_empty())
        .or_else(|| stepper.placeable_name(id))?;
    let tag = stepper
        .entity_descriptor(index)
        .and_then(|entity| entity.tag.as_deref());
    (!name.is_empty() && tag != Some(name.as_str())).then_some(name)
}

/// The name of someone in the party.
#[must_use]
pub fn name_of(play: &Play, id: EntityId) -> String {
    let sheet = play
        .stepper
        .character_sheet(id)
        .and_then(|sheet| sheet.name);
    sheet
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Unnamed".to_owned())
}

/// The name of the picture of someone's face.
#[must_use]
pub fn portrait(play: &Play, index: usize) -> Option<String> {
    let (template, looks, is_player) = play.stepper.portrait_source(index)?;
    let usual = play.portrait(template, looks, is_player)?;
    let stage = play.stepper.dark_stage(index);
    let dark = play
        .audio
        .dark_looks()
        .portrait(&usual, stage)
        .map(str::to_owned);
    Some(dark.unwrap_or(usual))
}

/// Shown until the area has been read.
pub fn loading() -> Element<Follow> {
    follow(
        |tree| tree.resource::<View>().map_or(0, |view| view.waiting),
        |_, waiting| {
            let words = if *waiting > 0 {
                format!("{waiting} models to go")
            } else {
                String::new()
            };
            center()
                .fill()
                .draw(|_, _, painter| {
                    let everything = painter.rect();
                    painter.canvas.fill_rect(everything, DEEP.with_alpha(255));
                })
                .child(
                    column()
                        .gap(10.0)
                        .child(
                            label("Loading")
                                .uppercase()
                                .style("Heading")
                                .align_x(Align::Center),
                        )
                        .child(label(&words).style("Faint").align_x(Align::Center)),
                )
        },
    )
    .fill()
}

/// Something that the player can do, with one of the digits or a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deed {
    Attack,
    Mode(AttackMode),
    Power { spell: i32, is_hostile: bool },
    Item { item: ItemId, needs_enemy: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Slot {
    deed: Deed,
    name: String,
    icon: Option<String>,
    is_usable: bool,
    count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Frame {
    index: Option<usize>,
    name: String,
    portrait: Option<String>,
    is_leader: bool,
    health: [i32; 2],
    force: [i32; 2],
    orders: usize,
    levels_up: bool,
}

/// Over the world, below the pages.
pub fn spawn(tree: &mut Tree, parent: Node) -> Node {
    let hud = tree.add(
        parent,
        plain().name("hud").fill().mouse(MouseFilter::Ignore),
    );
    // The bars and the colour that a scene fades to are below all words.
    tree.add(
        hud,
        plain().fill().untouchable().draw(|tree, _, painter| {
            let everything = painter.rect();
            let Some(play) = tree.resource::<Play>() else {
                return;
            };
            if tree.resource::<View>().is_some_and(|view| view.letterbox) {
                let high = everything.size().y * BAR;
                let Rect { min, max } = everything;
                painter.canvas.fill_rect(
                    Rect {
                        min,
                        max: Vec2::new(max.x, min.y + high),
                    },
                    Color::BLACK,
                );
                painter.canvas.fill_rect(
                    Rect {
                        min: Vec2::new(min.x, max.y - high),
                        max,
                    },
                    Color::BLACK,
                );
            }
            let fade = play.stepper.snapshot().presentation.fade;
            if fade.alpha_permille > 0 {
                let part = |share: u16| (u32::from(share.min(1000)) * 255 / 1000) as u8;
                let [r, g, b] = fade.colour.map(part);
                painter
                    .canvas
                    .fill_rect(everything, Color::rgba(r, g, b, part(fade.alpha_permille)));
            }
            painter.redraw_in(0.0);
        }),
    );
    tree.add(hud, plain().fill().untouchable().draw(draw_name));
    tree.add(hud, only_in_play(party).place(Place::TopLeft, 12.0));
    tree.add(hud, only_in_play(target).place(Place::Top, 12.0));
    tree.add(hud, only_in_play(messages).place(Place::BottomLeft, 12.0));
    tree.add(hud, only_in_play(bar).place(Place::Bottom, 12.0));
    tree.add(hud, only_in_play(items).place(Place::BottomRight, 12.0));
    tree.add(hud, only_in_play(paused).place(Place::Center, 0.0));
    let news = tree.add(hud, notices().most(5).place(Place::Top, 12.0));
    tree.insert_resource(News(news));
    tree.attach(hud, Hud { bark: None });
    hud
}

/// A part of the interface that is only there while the player plays.
fn only_in_play(part: impl Fn() -> Element<Follow> + 'static) -> Element<Follow> {
    follow(
        |tree| shown(tree) == Shown::World,
        move |_, is_shown| {
            if *is_shown {
                Child::from(part())
            } else {
                plain().untouchable().into()
            }
        },
    )
    .mouse(MouseFilter::Ignore)
}

/// The list that news go to. A resource of the tree.
#[derive(Debug, Clone, Copy)]
struct News(Node);

/// Tell the player something in passing.
pub(super) fn tell(tree: &mut Tree, text: &str) {
    if let Some(News(list)) = tree.resource::<News>().copied() {
        tree.notify(list, text);
    }
}

/// Tells the news, and listens for the keys of the bar.
#[derive(Debug)]
struct Hud {
    /// The line that someone calls out, and how long it is still there.
    bark: Option<(Node, f32)>,
}

impl Behavior for Hud {
    fn process(&mut self, tree: &mut Tree, hud: Node, delta: f32) {
        self.show_barks(tree, hud, delta);
        if shown(tree) != Shown::World {
            return;
        }
        let news = with_play(tree, |play| {
            let news = play.stepper.take_item_notices();
            let mut news: Vec<String> = news.iter().map(|notice| notice.line()).collect();
            news.extend(play.failure.take());
            news.extend(
                Some(std::mem::take(&mut play.content_note)).filter(|note| !note.is_empty()),
            );
            news
        });
        for text in news {
            tell(tree, &text);
        }
        let Some(input) = tree.resource::<Input>() else {
            return;
        };
        let pressed = |name: &str| input.actions.pressed(name);
        let digit = (0..SLOTS).find(|place| pressed(&keys::slot(*place)));
        let (next, previous) = (pressed("next_target"), pressed("previous_target"));
        let attacks = pressed("attack_target");
        let (clears_last, clears_all) = (pressed("clear_last_order"), pressed("clear_all_orders"));
        let deed = if attacks {
            Some(Deed::Attack)
        } else {
            digit.and_then(|place| {
                slots(tree.resource::<Play>()?)
                    .get(place)
                    .map(|slot| slot.deed)
            })
        };
        if next || previous {
            choose_target(tree, if next { 1 } else { -1 });
        }
        if let Some(deed) = deed {
            act(tree, deed);
        }
        if clears_last || clears_all {
            with_play(tree, |play| {
                let own = play
                    .stepper
                    .combat_status()
                    .into_iter()
                    .find(|row| row.leader);
                let last = own.and_then(|row| row.orders.last().map(|order| order.action));
                if clears_all || last.is_some() {
                    _ = play
                        .stepper
                        .clear_orders(None, last.filter(|_| !clears_all));
                }
            });
        }
    }
}

impl Hud {
    fn show_barks(&mut self, tree: &mut Tree, hud: Node, delta: f32) {
        if let Some((node, left)) = &mut self.bark {
            *left -= delta;
            if *left <= 0.0 {
                tree.free_later(*node);
                self.bark = None;
            }
        }
        let Some(play) = tree.resource::<Play>() else {
            return;
        };
        let bark = play.events.iter().rev().find_map(|event| match event {
            CoreEvent::Presentation {
                change: PresentationChange::Bark { entity, strref },
                ..
            } => {
                let text = u32::try_from(*strref)
                    .ok()
                    .and_then(|text| play.stepper.named_text(text))?;
                let index = play.stepper.index_of(*entity);
                Some((index.and_then(|index| name_at(&play.stepper, index)), text))
            }
            _ => None,
        });
        let Some((who, text)) = bark else { return };
        if let Some((node, _)) = self.bark.take() {
            tree.free_later(node);
        }
        let seconds = BARK.0 + BARK.1 * text.chars().count() as f32;
        let mut words = column();
        if let Some(who) = who {
            words = words.child(label(&who).style("Section"));
        }
        let words = words.child(label(&text).wrap(Wrap::WordSmart).min_width(260.0));
        let bubble = panel()
            .style("Small")
            .name("bark")
            .untouchable()
            .at(330.0, 12.0, 280.0, 0.0);
        self.bark = Some((tree.add(hud, bubble.child(words)), seconds));
    }
}

/// The name of what the mouse is on, above it.
fn draw_name(tree: &Tree, _: Node, painter: &mut Painter<'_>) {
    painter.redraw_in(0.0);
    let (Some(play), Some(view)) = (tree.resource::<Play>(), tree.resource::<View>()) else {
        return;
    };
    let Some(index) = view.hovered.and_then(|id| play.stepper.index_of(id)) else {
        return;
    };
    let Some(name) = name_at(&play.stepper, index) else {
        return;
    };
    let height = match play.stepper.entity_kind(index) {
        Some(EntityKind::Creature | EntityKind::Player) => 2.0,
        Some(EntityKind::Door) => 2.4,
        _ => 1.1,
    };
    let place = play.position(index) + Vec3::Y * height;
    let Some(at) = view.camera.project(place, painter.size()) else {
        return;
    };
    let half = Vec2::new(150.0, SIZE);
    let line = Rect::from_center(at - Vec2::Y * SIZE, half * 2.0);
    let style = painter
        .named_style("Label", None)
        .text_style(Piece::Text, State::Normal);
    let width = painter
        .fonts
        .layout(
            &[siloxide::canvas::Span::new(&name, style)],
            &Default::default(),
        )
        .size()
        .x;
    let around = Rect::from_center(line.center(), Vec2::new(width + 18.0, SIZE * 1.7));
    draw_box(painter.canvas, around, 5.0, DEEP, LINE);
    painter.text_in(line, &name, style, Align::Center);
}

fn party() -> Element<Follow> {
    follow(
        |tree| tree.resource::<Play>().map(frames).unwrap_or_default(),
        |tree, frames| {
            let frames: Vec<_> = frames.iter().map(|frame| frame_of(tree, frame)).collect();
            column().gap(6.0).children(frames)
        },
    )
}

fn frames(play: &Play) -> Vec<Frame> {
    let stepper = &play.stepper;
    let waiting: Vec<_> = stepper
        .party_members()
        .into_iter()
        .filter(|one| one.pending_level.is_some())
        .collect();
    let rows = stepper.combat_status().into_iter();
    rows.map(|row| Frame {
        index: row.entity,
        portrait: row.entity.and_then(|index| portrait(play, index)),
        is_leader: row.leader,
        health: [row.hp, row.max_hp],
        force: [row.fp, row.max_fp],
        orders: row.orders.len(),
        levels_up: waiting.iter().any(|one| one.index == row.entity),
        name: if row.name.trim().is_empty() {
            "Unnamed".to_owned()
        } else {
            row.name
        },
    })
    .collect()
}

fn share([now, most]: [i32; 2]) -> f32 {
    if most > 0 {
        (now as f32 / most as f32).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn frame_of(tree: &Tree, frame: &Frame) -> Element<ButtonBox> {
    let mut bars = column().gap(3.0).min_width(170.0).child(
        row()
            .child(
                label(&frame.name)
                    .style(if frame.is_leader { "Gold" } else { "Label" })
                    .ellipsis()
                    .expand_x(),
            )
            .child(label(&format!("{}/{}", frame.health[0], frame.health[1])).style("Faint")),
    );
    bars = bars.child(
        progress(share(frame.health))
            .style("HealthBar")
            .min_height(6.0)
            .expand_x(),
    );
    if frame.force[1] > 0 {
        bars = bars.child(
            progress(share(frame.force))
                .style("ForceBar")
                .min_height(4.0)
                .expand_x(),
        );
    }
    if frame.orders > 0 {
        bars = bars.child(label(&format!("{} orders", frame.orders)).style("Faint"));
    }
    if frame.levels_up {
        bars = bars.child(label("Level up").style("Good"));
    }
    let mut line = row().gap(8.0);
    if let Some((picture, _)) = icons::find(tree, frame.portrait.as_deref()) {
        line = line.child(siloxide::ui::picture(picture, Vec2::splat(46.0)));
    }
    let index = frame.index;
    button_box(line.child(bars))
        .style("Slot")
        .name(&frame.name)
        .label(&frame.name)
        .on_press(move |tree, _| {
            if let Some(index) = index {
                // Someone who cannot lead stays where they are.
                with_play(tree, |play| _ = play.stepper.set_leader(index));
            }
        })
}

/// Whom the player looks at: whoever was clicked on, or else what the mouse is on.
fn aim(tree: &Tree) -> Option<usize> {
    let (play, view) = (tree.resource::<Play>()?, tree.resource::<View>()?);
    play.stepper.index_of(view.selected.or(view.hovered)?)
}

fn target() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let index = aim(tree)?;
            let name = name_at(&play.stepper, index)?;
            let is_enemy = play.stepper.is_attackable(index);
            let health = play
                .stepper
                .hp_bars()
                .into_iter()
                .find(|bar| bar.index == index);
            Some((name, is_enemy, health.map(|bar| [bar.hp, bar.max_hp])))
        },
        |_, target| {
            let Some((name, is_enemy, health)) = target else {
                return Child::from(plain().untouchable());
            };
            let name = label(name).name("target").align_x(Align::Center);
            let mut words = column()
                .gap(4.0)
                .min_width(220.0)
                .child(name.style(if *is_enemy { "Error" } else { "Label" }));
            if let Some(health) = health {
                words = words.child(
                    progress(share(*health))
                        .style("HealthBar")
                        .min_height(6.0)
                        .expand_x(),
                );
            }
            panel().style("Small").untouchable().child(words).into()
        },
    )
}

fn messages() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree
                .resource::<Play>()
                .filter(|play| play.stepper.combat_status().iter().any(|row| row.in_combat));
            let log = play
                .map(|play| play.stepper.message_log())
                .unwrap_or_default();
            log[log.len().saturating_sub(LINES)..].to_vec()
        },
        |_, lines| {
            let lines = lines.iter().map(|line| {
                label(line)
                    .style("Faint")
                    .wrap(Wrap::WordSmart)
                    .min_width(360.0)
            });
            column().gap(1.0).untouchable().children(lines)
        },
    )
}

/// What stands on the bar: to attack, the ways to attack, and the powers.
fn slots(play: &Play) -> Vec<Slot> {
    let stepper = &play.stepper;
    let mut slots = vec![Slot {
        deed: Deed::Attack,
        name: "Attack".to_owned(),
        icon: stepper.leader_weapon_icon_resref(),
        is_usable: true,
        count: 1,
    }];
    slots.extend(stepper.attack_modes().into_iter().map(|mode| Slot {
        deed: Deed::Mode(mode.mode),
        name: words_of(&format!("{:?}", mode.mode)),
        icon: stepper.mode_icon_resref(mode.mode),
        is_usable: mode.fits,
        count: 1,
    }));
    let powers = stepper
        .leader_id()
        .map(|leader| stepper.powers(leader))
        .unwrap_or_default();
    slots.extend(powers.into_iter().map(|power| Slot {
        deed: Deed::Power {
            spell: power.spell,
            is_hostile: power.hostile,
        },
        name: stepper.power_name(power.spell).unwrap_or(power.label),
        icon: stepper.power_icon_resref(power.spell),
        is_usable: power.affordable && power.blocked.is_none(),
        count: 1,
    }));
    slots.truncate(SLOTS);
    slots
}

/// `PowerAttack` as "Power attack".
fn words_of(name: &str) -> String {
    let mut words = String::new();
    for (place, letter) in name.char_indices() {
        if place > 0 && letter.is_uppercase() {
            words.push(' ');
            words.extend(letter.to_lowercase());
        } else {
            words.push(letter);
        }
    }
    words
}

/// The action bar is there while someone fights, or an enemy is looked at.
fn bar() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let fights = play.stepper.combat_status().iter().any(|row| row.in_combat);
            let looks_at_enemy = aim(tree).is_some_and(|index| play.stepper.is_attackable(index));
            (fights || looks_at_enemy).then(|| slots(play))
        },
        |tree, slots| {
            let slots: Vec<_> = slots
                .iter()
                .flatten()
                .enumerate()
                .map(|(place, slot)| slot_of(tree, slot, Some(place)))
                .collect();
            row().gap(5.0).children(slots)
        },
    )
}

fn items() -> Element<Follow> {
    follow(
        |tree| {
            let play = tree.resource::<Play>()?;
            let rows = play.stepper.quickbar().into_iter();
            Some(
                rows.map(|row| Slot {
                    deed: Deed::Item {
                        item: row.entry.item,
                        needs_enemy: row.entry.hostile || row.entry.thrown,
                    },
                    name: row.name,
                    icon: row.icon_resref,
                    is_usable: true,
                    count: row.entry.count,
                })
                .collect::<Vec<_>>(),
            )
        },
        |tree, slots| {
            let slots: Vec<_> = slots
                .iter()
                .flatten()
                .map(|slot| slot_of(tree, slot, None))
                .collect();
            grid(6).gap(5.0, 5.0).children(slots)
        },
    )
}

/// `digit` is the place on the bar, from 0.
fn slot_of(tree: &Tree, slot: &Slot, digit: Option<usize>) -> Element<ButtonBox> {
    let mut content = column().gap(1.0).min_size(54.0, 54.0);
    let picture = icons::find(tree, slot.icon.as_deref());
    content = match picture {
        Some((picture, _)) => {
            content.child(siloxide::ui::picture(picture, Vec2::splat(36.0)).align_x(Align::Center))
        }
        None => content.child(
            label(&slot.name)
                .wrap(Wrap::WordSmart)
                .style("Caption")
                .max_width(54.0)
                .expand_y(),
        ),
    };
    let corner = match digit {
        Some(place) => ((place + 1) % 10).to_string(),
        None if slot.count > 1 => format!("×{}", slot.count),
        None => String::new(),
    };
    let deed = slot.deed;
    button_box(content.child(label(&corner).style("Caption").align_x(Align::End)))
        .style("Slot")
        .name(&slot.name)
        .label(&slot.name)
        .tooltip(&slot.name)
        .disabled(!slot.is_usable)
        .on_press(move |tree, _| act(tree, deed))
}

/// Hand the core an order. It decides what comes of it, and the log says why nothing did.
fn act(tree: &mut Tree, deed: Deed) {
    let aim = aim(tree);
    let sent = with_play(tree, |play| {
        let stepper = &mut play.stepper;
        let enemy = aim.filter(|index| stepper.is_attackable(*index));
        let fights = stepper
            .combat_status()
            .iter()
            .any(|row| row.leader && row.in_combat);
        // In a fight an order waits for its turn; otherwise it is done at once.
        let queue = if fights {
            QueueMode::Order
        } else {
            QueueMode::Replace
        };
        let result = match deed {
            Deed::Attack => stepper.attack_queued(enemy?, queue),
            Deed::Mode(mode) => stepper.mode_attack_queued(mode, enemy?, queue),
            Deed::Power {
                spell,
                is_hostile: true,
            } => stepper.cast_power_queued(spell, Some(enemy?), queue),
            Deed::Power { spell, .. } => stepper.cast_power_queued(spell, None, queue),
            Deed::Item {
                item,
                needs_enemy: true,
            } => stepper.use_item_queued(item, Some(enemy?), queue),
            Deed::Item { item, .. } => stepper.use_item_queued(item, None, QueueMode::Free),
        };
        Some(result.map(|_| ()))
    });
    match sent {
        Some(Ok(())) => {}
        Some(Err(error)) => log::warn!("the order could not be given: {error:?}"),
        None => log::info!("that needs an enemy to be chosen"),
    }
}

/// Go to the next enemy around the leader, from near to far.
fn choose_target(tree: &mut Tree, step: isize) {
    let found = tree.resource::<Play>().and_then(|play| {
        let stepper = &play.stepper;
        let eye = play.position(play.focus()?);
        let mut enemies: Vec<(usize, f32)> = (0..stepper.entity_count())
            .filter(|index| {
                stepper.is_attackable(*index)
                    && stepper.entity_alive(*index)
                    && !stepper.entity_hidden(*index)
            })
            .map(|index| (index, play.position(index).distance(eye)))
            .collect();
        enemies.sort_by(|one, other| one.1.total_cmp(&other.1));
        let now = aim(tree).and_then(|index| enemies.iter().position(|enemy| enemy.0 == index));
        let count = enemies.len() as isize;
        let place = match now {
            _ if count == 0 => return None,
            Some(now) => (now as isize + step).rem_euclid(count),
            None => 0,
        };
        stepper.entity_id(enemies[place as usize].0)
    });
    if let Some(view) = tree.resource_mut::<View>() {
        view.selected = found;
    }
}

fn paused() -> Element<Follow> {
    follow(
        |tree| {
            tree.resource::<Play>()
                .is_some_and(|play| play.stepper.tactical_pause())
        },
        |_, is_paused| {
            if *is_paused {
                Child::from(
                    label("Paused")
                        .uppercase()
                        .style("Heading")
                        .tint(CYAN)
                        .untouchable(),
                )
            } else {
                plain().untouchable().into()
            }
        },
    )
    .mouse(MouseFilter::Ignore)
}

/// How much of its health someone has, in words for the pages.
pub(super) fn health_bar(now: i32, most: i32) -> Element<Progress> {
    let hurt = if share([now, most]) < 0.3 { ERROR } else { HP };
    progress(share([now, most]))
        .style("HealthBar")
        .tint(hurt)
        .min_height(8.0)
        .expand_x()
}

/// A button that opens a page.
pub(super) fn page_button(text: &str, page: Page) -> Element<Button> {
    button(text)
        .style("Choice")
        .on_press(move |tree, _| open(tree, Some(page)))
}
