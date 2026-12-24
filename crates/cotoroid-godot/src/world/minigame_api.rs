// SPDX-License-Identifier: GPL-3.0-or-later

//! The real minigames' part of the `CotoroidWorld` node (protocol v36,
//! ADR-0049): the scene reads the session the core reports and sends the held
//! input and the aim. Glue only: the stepper holds the logic
//! (`stepper/minigame.rs`) and the core decides every outcome. Positions are
//! integer millimetres in the core's axes; the scene converts. The clock is
//! never held for a session.

use cotoroid_protocol::{CoreEvent, MinigameKind, Position};
use godot::prelude::*;

use super::{CotoroidWorld, saturating_i64};

fn gs(s: &str) -> Variant {
    GString::from(s).to_variant()
}

fn kind_word(kind: MinigameKind) -> &'static str {
    match kind {
        MinigameKind::Race => "race",
        MinigameKind::Turret => "turret",
        _ => "other",
    }
}

fn pos(p: Position) -> Variant {
    PackedInt64Array::from([p.x_mm, p.y_mm, p.z_mm].as_slice()).to_variant()
}

fn ints<const N: usize>(v: [i64; N]) -> Variant {
    PackedInt64Array::from(v.as_slice()).to_variant()
}

fn q30(v: [i32; 4]) -> Variant {
    PackedInt32Array::from(v.as_slice()).to_variant()
}

fn strings(v: &[String]) -> Variant {
    let mut a = PackedStringArray::new();
    for s in v {
        a.push(&GString::from(s.as_str()));
    }
    a.to_variant()
}

fn event_dict(e: &CoreEvent) -> Option<VarDictionary> {
    let mut d = VarDictionary::new();
    match e {
        CoreEvent::MinigameOpened { kind, .. } => {
            d.set("type", &gs("opened"));
            d.set("kind", &gs(kind_word(*kind)));
        }
        CoreEvent::MinigameClosed { .. } => d.set("type", &gs("closed")),
        CoreEvent::MinigameShot {
            bullet,
            shooter,
            bank,
            ..
        } => {
            d.set("type", &gs("shot"));
            d.set("bullet", i64::from(*bullet));
            d.set("shooter", i64::from(*shooter));
            d.set("bank", i64::from(*bank));
        }
        CoreEvent::MinigameBulletEnded { bullet, hit, .. } => {
            d.set("type", &gs("bullet_ended"));
            d.set("bullet", i64::from(*bullet));
            d.set("hit", hit.map_or(-1, i64::from));
        }
        CoreEvent::MinigameContact {
            follower, obstacle, ..
        } => {
            d.set("type", &gs("contact"));
            d.set("follower", follower.map_or(-1, i64::from));
            d.set("obstacle", obstacle.map_or(-1, i64::from));
        }
        CoreEvent::MinigameDamaged {
            follower, change, ..
        } => {
            d.set("type", &gs("damaged"));
            d.set("follower", i64::from(*follower));
            d.set("change", i64::from(*change));
        }
        CoreEvent::MinigameFollowerDied { follower, .. } => {
            d.set("type", &gs("died"));
            d.set("follower", i64::from(*follower));
        }
        CoreEvent::MinigameAnimation {
            follower,
            animation,
            looping,
            queue,
            overlay,
            ..
        } => {
            d.set("type", &gs("animation"));
            d.set("follower", i64::from(*follower));
            d.set("animation", &gs(animation));
            d.set("looping", i64::from(*looping));
            d.set("queue", i64::from(*queue));
            d.set("overlay", i64::from(*overlay));
        }
        CoreEvent::MinigameAnimationRemoved {
            follower,
            animation,
            ..
        } => {
            d.set("type", &gs("animation_removed"));
            d.set("follower", i64::from(*follower));
            d.set("animation", &gs(animation));
        }
        _ => return None,
    }
    Some(d)
}

#[godot_api(secondary)]
impl CotoroidWorld {
    /// The interpolation fraction between the last two ticks (0 to 1), for
    /// placing the craft and the followers between ticks.
    #[func]
    fn minigame_alpha(&self) -> f64 {
        self.alpha()
    }

    /// Whether the current area declares a minigame (a race track:
    /// `World::minigame_decl`), open or not. The autosave policy saves
    /// neither on going into one nor on coming back from it (ADR-0057
    /// amendment 1).
    #[func]
    fn area_is_minigame(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(|s| s.world.minigame_decl().is_some())
    }

    /// Whether a real minigame session is open (the control view's context).
    #[func]
    fn minigame_open(&self) -> bool {
        self.stepper
            .as_ref()
            .is_some_and(crate::stepper::Stepper::minigame_open)
    }

    /// `race`, `turret` or `other` while a session is open, else empty.
    #[func]
    fn minigame_kind(&self) -> GString {
        self.stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::minigame_kind)
            .map(|k| GString::from(kind_word(k)))
            .unwrap_or_default()
    }

    /// Counts sessions opened; a scene that sees it change rebuilds.
    #[func]
    fn minigame_serial(&self) -> i64 {
        self.stepper
            .as_ref()
            .map_or(0, |s| saturating_i64(s.minigame_serial()))
    }

    /// The moving state of the session: `kind`, `clock_ticks`, `craft`
    /// (`position`, `offset_micro`, `speed_milli`, `target_speed_milli`,
    /// `raises`, `hit_points`, `max_hit_points`, `invulnerable`,
    /// `rotation_q30`), `followers` (`index`, `position`, `rotation_q30`,
    /// `hit_points`), `gone`, `bullets` (`id`, `shooter`, `bank`, `position`),
    /// `speed_blur_milli` (-1 for none) and `clip_mm`. Empty without a
    /// session. Positions are `[x, y, z]` millimetres.
    #[func]
    fn minigame_view(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(v) = self
            .stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::minigame_view)
        else {
            return d;
        };
        d.set("kind", &gs(kind_word(v.kind)));
        d.set("clock_ticks", saturating_i64(v.clock_ticks));
        let mut c = VarDictionary::new();
        c.set("position", &pos(v.craft.position));
        c.set("offset_micro", &ints(v.craft.offset_micro));
        c.set("speed_milli", v.craft.speed_milli);
        c.set("target_speed_milli", v.craft.target_speed_milli);
        c.set("raises", i64::from(v.craft.raises));
        c.set("hit_points", i64::from(v.craft.hit_points));
        c.set("max_hit_points", i64::from(v.craft.max_hit_points));
        c.set("invulnerable", v.craft.invulnerable);
        c.set("rotation_q30", &q30(v.craft.rotation_q30));
        d.set("craft", &c.to_variant());
        let mut followers: Array<VarDictionary> = Array::new();
        for f in &v.followers {
            let mut fd = VarDictionary::new();
            fd.set("index", i64::from(f.index));
            fd.set("position", &pos(f.position));
            fd.set("rotation_q30", &q30(f.rotation_q30));
            fd.set("hit_points", i64::from(f.hit_points));
            followers.push(&fd);
        }
        d.set("followers", &followers.to_variant());
        let mut gone = PackedInt32Array::new();
        for g in &v.gone {
            gone.push(i32::from(*g));
        }
        d.set("gone", &gone.to_variant());
        let mut bullets: Array<VarDictionary> = Array::new();
        for b in &v.bullets {
            let mut bd = VarDictionary::new();
            bd.set("id", i64::from(b.id));
            bd.set("shooter", i64::from(b.shooter));
            bd.set("bank", i64::from(b.bank));
            bd.set("position", &pos(b.position));
            bullets.push(&bd);
        }
        d.set("bullets", &bullets.to_variant());
        d.set("speed_blur_milli", v.speed_blur_milli.map_or(-1, i64::from));
        d.set("clip_mm", &ints([v.clip_mm.0, v.clip_mm.1]));
        d
    }

    /// The static scene of the session (the core's pure query): `kind`,
    /// `camera`, `camera_rotate_micro`, `camera_view_angle_milli`, `music`,
    /// `followers` (`index`, `role`, `models`, `track`, `track_position`,
    /// `radius_mm`, `sounds` as `[name, resref]` pairs, `banks` with
    /// `gun_model`, `bullet_model`, `fire_sound`, `collision_sound`) and
    /// `obstacles` (`index`, `model`, `position`). Empty without a session.
    #[func]
    fn minigame_scene(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(v) = self
            .stepper
            .as_ref()
            .and_then(crate::stepper::Stepper::minigame_scene)
        else {
            return d;
        };
        d.set("kind", &gs(kind_word(v.kind)));
        d.set("camera", &gs(&v.camera));
        d.set("camera_rotate_micro", &ints(v.camera_rotate_micro));
        d.set("camera_view_angle_milli", v.camera_view_angle_milli);
        d.set("music", &gs(&v.music));
        let mut followers: Array<VarDictionary> = Array::new();
        for f in &v.followers {
            let mut fd = VarDictionary::new();
            fd.set("index", i64::from(f.index));
            fd.set("role", i64::from(f.role));
            fd.set("models", &strings(&f.models));
            fd.set("track", &gs(&f.track));
            fd.set("track_position", &pos(f.track_position));
            fd.set("radius_mm", f.radius_mm);
            let mut sounds: Array<PackedStringArray> = Array::new();
            for (name, resref) in &f.sounds {
                let mut pair = PackedStringArray::new();
                pair.push(&GString::from(name.as_str()));
                pair.push(&GString::from(resref.as_str()));
                sounds.push(&pair);
            }
            fd.set("sounds", &sounds.to_variant());
            let mut banks: Array<VarDictionary> = Array::new();
            for b in &f.banks {
                let mut bd = VarDictionary::new();
                bd.set("gun_model", &gs(&b.gun_model));
                bd.set("bullet_model", &gs(&b.bullet_model));
                bd.set("fire_sound", &gs(&b.fire_sound));
                bd.set("collision_sound", &gs(&b.collision_sound));
                banks.push(&bd);
            }
            fd.set("banks", &banks.to_variant());
            followers.push(&fd);
        }
        d.set("followers", &followers.to_variant());
        let mut obstacles: Array<VarDictionary> = Array::new();
        for o in &v.obstacles {
            let mut od = VarDictionary::new();
            od.set("index", i64::from(o.index));
            od.set("model", &gs(&o.model));
            od.set("position", &pos(o.position));
            obstacles.push(&od);
        }
        d.set("obstacles", &obstacles.to_variant());
        d
    }

    /// Sets the held input: `steer` in -1000..=1000 (negative left) and
    /// whether fire and jump are held. Queues `MinigameInput` only when it
    /// changed; the command's id, or -1 when nothing was queued (no change, or no world).
    #[func]
    fn minigame_set_input(&mut self, steer: i64, fire: bool, jump: bool) -> i64 {
        let steer = i16::try_from(steer.clamp(-1000, 1000)).unwrap_or(0);
        self.stepper
            .as_mut()
            .and_then(|s| s.set_minigame_input(steer, fire, jump))
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// Turns the turret's aim by `x_deg` and `z_deg` degrees. Quantised
    /// half-even to thousandths of a degree with the remainder carried; the
    /// command's id, or -1 when it came to nothing.
    #[func]
    fn minigame_aim(&mut self, x_deg: f64, z_deg: f64) -> i64 {
        self.stepper
            .as_mut()
            .and_then(|s| s.add_minigame_aim(x_deg, z_deg))
            .map_or(-1, |id| saturating_i64(id.0))
    }

    /// The session's events since the last call, oldest first, one dictionary
    /// each with a `type` (`opened`, `closed`, `shot`, `bullet_ended`,
    /// `contact`, `damaged`, `died`, `animation`, `animation_removed`).
    #[func]
    fn minigame_take_events(&mut self) -> Array<VarDictionary> {
        let mut out: Array<VarDictionary> = Array::new();
        if let Some(s) = self.stepper.as_mut() {
            for e in s.take_minigame_events() {
                if let Some(d) = event_dict(&e) {
                    out.push(&d);
                }
            }
        }
        out
    }
}
