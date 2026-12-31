// SPDX-License-Identifier: GPL-3.0-or-later
//! The map of the area as the small map in the corner and the large one on its page show it (`area_map_view.gd`): the
//! picture, what has been explored, the notes and the party.

use std::f32::consts::FRAC_PI_2;

use cotoroid_frontend::area_map::AreaMap;
use cotoroid_resources::ResourceType;
use siloxide::canvas::{InlineImage, TextureId};
use siloxide::gpu::Gpu;
use siloxide::pictures::NamedPicture;
use siloxide::prelude::*;

use super::hud::name_at;
use super::icons;
use super::theme::{COLORS, SIZE};
use crate::play::Play;

/// The size of the pictures, of which the map only takes a part.
const PICTURE: Vec2 = Vec2::new(512.0, 256.0);
/// What has been explored is looked at again after this many seconds.
const REFRESH: f32 = 0.25;
/// Points of the fog in a cell of the grid.
const FINE: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub text: String,
    /// In units of the map.
    pub at: Vec2,
}

/// What is known of the area. A resource of the tree.
#[derive(Default)]
pub struct Chart {
    /// The game, the module and the area that this is about.
    about: Option<(u64, u64, String)>,
    map: Option<AreaMap>,
    pub name: String,
    pub notes: Vec<Note>,
    cells: Vec<u8>,
    fog: Option<(Explored, TextureId)>,
    wait: f32,
    /// It goes from the graphics card when this does.
    picture: Option<NamedPicture>,
}

impl std::fmt::Debug for Chart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Chart")
            .field("about", &self.about)
            .field("notes", &self.notes)
            .finish_non_exhaustive()
    }
}

/// How far the mist has moved over a cell that is seen and has unseen ones beside it. It never moves back over what is
/// unseen. Row by row, with [`FINE`] points for each cell; 255 is seen.
fn feathered(columns: usize, rows: usize, explored: &[u8]) -> Vec<u8> {
    let is_seen = |column: usize, row: usize| explored[row * columns + column] != 0;
    let mut fine = vec![0; columns * rows * FINE * FINE];
    for (place, point) in fine.iter_mut().enumerate() {
        let (x, y) = (place % (columns * FINE), place / (columns * FINE));
        let (column, row) = (x / FINE, y / FINE);
        if !is_seen(column, row) {
            continue;
        }
        let middle = |fine: usize| (fine as f32 + 0.5) / FINE as f32;
        let at = Vec2::new(middle(x), middle(y));
        let mut nearest = 1.0_f32;
        for other_row in row.saturating_sub(1)..(row + 2).min(rows) {
            for other in column.saturating_sub(1)..(column + 2).min(columns) {
                if !is_seen(other, other_row) {
                    let low = Vec2::new(other as f32, other_row as f32);
                    let gap = (low - at).max(at - low - 1.0).max(Vec2::ZERO);
                    nearest = nearest.min(gap.length());
                }
            }
        }
        *point = (nearest * 255.0) as u8;
    }
    fine
}

impl Chart {
    /// Look at the area again if it is time to, or at once. It is empty while there is no map of it.
    pub fn update(&mut self, tree: &mut Tree, play: &Play, delta: f32, now: bool) {
        self.wait -= delta;
        let area = play.module().map(|module| module.area.clone());
        let about = area.map(|area| (play.game, play.stepper.module_serial(), area));
        let is_new = self.about != about;
        if !is_new && !now && self.wait > 0.0 {
            return;
        }
        self.wait = REFRESH;
        if is_new {
            self.free(tree);
            *self = Self {
                map: about.as_ref().and_then(|(_, _, area)| read(play, area)),
                about,
                wait: REFRESH,
                ..Self::default()
            };
            self.name = self.name_of(play);
        }
        let Some(map) = &self.map else { return };
        let stepper = &play.stepper;
        let cells = map.explored(stepper.explored_ground(), &stepper.revealed_map());
        if cells != self.cells || self.fog.is_none() {
            self.cells = cells;
            self.show_fog(tree);
        }
        self.notes = self.seen_notes(play);
        if self.picture.is_none() {
            self.show_picture(tree);
        }
    }

    fn name_of(&self, play: &Play) -> String {
        let Some(name) = self.map.as_ref().map(|map| &map.name) else {
            return String::new();
        };
        let known = name.strref.and_then(|text| play.stepper.talk_text(text));
        let own = || Some(play.stepper.own_text(&name.substrings.first()?.text));
        known.or_else(own).unwrap_or_default()
    }

    fn show_fog(&mut self, tree: &mut Tree) {
        let (Some(map), Some(gpu)) = (&self.map, tree.resource::<Gpu>().cloned()) else {
            return;
        };
        let (columns, rows) = (map.columns() as usize, map.rows() as usize);
        if self.cells.len() < columns * rows {
            return;
        }
        if let Some((mut old, _)) = self.fog.take() {
            old.free(&gpu);
        }
        let size = [(columns * FINE) as u32, (rows * FINE) as u32];
        let Some(mut fog) = Explored::from_cells(size, feathered(columns, rows, &self.cells))
        else {
            return;
        };
        match fog.texture(&gpu) {
            Ok(texture) => self.fog = Some((fog, texture)),
            Err(error) => log::warn!("what is unexplored cannot be hidden: {error}"),
        }
    }

    /// Everything goes from the graphics card.
    pub fn free(&mut self, tree: &Tree) {
        if let (Some((mut fog, _)), Some(gpu)) = (self.fog.take(), tree.resource::<Gpu>()) {
            fog.free(gpu);
        }
    }

    fn show_picture(&mut self, tree: &mut Tree) {
        if let Some((_, _, area)) = &self.about {
            self.picture = icons::texture(tree, &format!("lbl_map{area}"));
        }
    }

    fn seen_notes(&self, play: &Play) -> Vec<Note> {
        let Some(map) = &self.map else {
            return Vec::new();
        };
        let stepper = &play.stepper;
        let pins = stepper.map_pin_overrides();
        let notes = map.notes.iter().filter_map(|note| {
            let (x, y) = note.position;
            let is_on = pins.get(&note.tag).copied().unwrap_or(note.enabled);
            let (column, row) = map.cell(x, y)?;
            let cell = usize::try_from(row * map.columns() + column).ok()?;
            if !is_on || self.cells.get(cell).is_none_or(|cell| *cell == 0) {
                return None;
            }
            let text = note.strref.and_then(|text| stepper.talk_text(text));
            let text = text.or_else(|| note.text.as_deref().map(|text| stepper.own_text(text)))?;
            Some(Note {
                text,
                at: self.place(x, y)?,
            })
        });
        notes.collect()
    }

    /// The size of the map in its own units. Nothing if there is no map.
    #[must_use]
    pub fn domain(&self) -> Option<Vec2> {
        let (width, height) = self.map.as_ref()?.domain;
        Some(Vec2::new(width.max(1) as f32, height.max(1) as f32))
    }

    /// The place on the map of one in the world, in metres of the core.
    fn place(&self, x: f32, y: f32) -> Option<Vec2> {
        let map = self.map.as_ref()?;
        Some(Vec2::from(map.to_map(x, y)) * self.domain()?)
    }

    /// Where the leader is on the map now.
    #[must_use]
    pub fn leader(&self, play: &Play) -> Option<Vec2> {
        let at = play.position(play.stepper.leader_index()?);
        self.place(at.x, -at.z)
    }

    /// The notes and the party. `scale` makes them smaller, and `chosen` is the note that the player picked.
    #[must_use]
    pub fn marks(&self, play: &Play, scale: f32, chosen: Option<usize>) -> Vec<MapMark> {
        let size = (SIZE * 0.5 * scale).max(3.0);
        let notes = self.notes.iter().enumerate().map(|(place, note)| {
            let (color, radius) = if chosen == Some(place) {
                (COLORS.highlight, size)
            } else {
                (COLORS.text, size * 0.7)
            };
            let corners = [Vec2::NEG_Y, Vec2::X, Vec2::Y, Vec2::NEG_X];
            let corners = corners.map(|corner| corner * radius);
            MapMark::polygon(note.at, corners, color).text(&note.text)
        });
        let mut marks: Vec<MapMark> = notes.collect();
        let turned = self.map.as_ref().map_or(0, AreaMap::arrow_turn_degrees) as f32;
        let mut party = play.stepper.map_party();
        // The leader is over the others.
        party.sort_by_key(|(_, leads, ..)| *leads);
        for (index, leads, _, _, facing) in party {
            let at = play.position(index);
            let Some(place) = self.place(at.x, -at.z) else {
                continue;
            };
            let look = if leads {
                MarkLook::Arrow {
                    color: COLORS.highlight,
                    size: size * 2.6,
                }
            } else {
                MarkLook::Dot {
                    color: COLORS.label,
                    radius: size * 0.6,
                }
            };
            let name = name_at(&play.stepper, index).unwrap_or_else(|| "Party member".to_owned());
            // The core's angles go the other way round, from the east.
            let turn = FRAC_PI_2 - facing - turned.to_radians();
            marks.push(MapMark::new(place, look).turn(turn).text(&name));
        }
        marks
    }

    /// The map to look at. Nothing if there is none.
    #[must_use]
    pub fn view(&self, marks: Vec<MapMark>) -> Option<Element<MapView>> {
        let domain = self.domain()?;
        let mut picture = InlineImage::new(self.texture(), domain);
        if self.picture.is_some() {
            picture.uv.max = domain.min(PICTURE) / PICTURE;
        } else {
            // Not every area has one, but where one has been is known all the same.
            picture.tint = COLORS.line.with_alpha(255);
        }
        let view = map_view(picture).marks(marks);
        Some(match &self.fog {
            Some((_, texture)) => view.fog(*texture, COLORS.cell.with_alpha(255)),
            None => view,
        })
    }

    fn texture(&self) -> TextureId {
        let picture = self.picture.as_ref();
        picture.map_or(TextureId::WHITE, NamedPicture::id)
    }

    /// What has to be the same for a map that is shown to stay as it is.
    #[must_use]
    pub fn state(&self) -> Option<(TextureId, Option<TextureId>)> {
        self.map.as_ref()?;
        Some((
            self.texture(),
            self.fog.as_ref().map(|(_, texture)| *texture),
        ))
    }
}

fn read(play: &Play, area: &str) -> Option<AreaMap> {
    let are = play.audio.read(area, ResourceType::Are).ok()??;
    let git = play.audio.read(area, ResourceType::Git).ok().flatten();
    let domain = play.audio.manager.game().traits().map_domain;
    AreaMap::read(&are, git.as_deref(), domain)
}

#[cfg(test)]
mod tests {
    use super::{FINE, feathered};

    #[test]
    fn the_edge_of_the_unknown_is_soft_and_hides_all_of_it() {
        // Two that are seen and one that is not.
        let fine = feathered(3, 1, &[1, 1, 0]);
        let row = &fine[..3 * FINE];
        assert!(row[..FINE].iter().all(|point| *point == 255));
        assert!(row[FINE..2 * FINE].windows(2).all(|pair| pair[0] > pair[1]));
        assert!(row[2 * FINE..].iter().all(|point| *point == 0));
    }
}
