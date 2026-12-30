// SPDX-License-Identifier: GPL-3.0-or-later
//! Alt+Enter goes to full screen and back. The engine does that and keeps the keys to itself, so the setting learns of it from
//! the window: it is kept for the next time and shown on the settings page (`window_keys.gd`).

use siloxide::app::{Window, WindowMode};
use siloxide::prelude::*;
use siloxide::settings::SettingsTree;

const SETTING: &str = "graphics.window_mode";

/// The mode that the window had when it was last looked at.
#[derive(Debug, Default)]
struct Watcher(Option<WindowMode>);

impl Behavior for Watcher {
    fn process(&mut self, tree: &mut Tree, _: NodeId, _: f32) {
        let Some(mode) = tree.resource::<Window>().map(Window::mode) else {
            return;
        };
        // Only a change counts: at the start the window may not be what the setting says.
        if self.0.replace(mode).is_none_or(|before| before == mode) {
            return;
        }
        let name = match mode {
            WindowMode::Borderless => "borderless",
            WindowMode::Exclusive => "fullscreen",
            WindowMode::Windowed => "windowed",
        };
        if tree.setting(SETTING).choice() != name {
            tree.set_setting(SETTING, name);
        }
    }
}

/// Remember what the player does with the window, for as long as the program runs.
pub fn spawn(tree: &mut Tree, parent: NodeId) {
    let node = tree.spawn(parent, "window mode");
    tree.attach(node, Watcher::default());
}
