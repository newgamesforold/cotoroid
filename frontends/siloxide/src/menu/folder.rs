// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking for a folder: in the system's window, or for whoever holds a gamepad in one that can be used with it.

use std::path::{Path, PathBuf};

use siloxide::app::{Answer, FileDialog, System};
use siloxide::prelude::*;
use siloxide::ui::folder_chooser;

/// Ask for a folder. The window for a gamepad calls `then` with it. For the system's own, the answer has to be polled.
pub fn ask(
    tree: &mut Tree,
    dialog: &FileDialog,
    then: impl Fn(&mut Tree, &Path) + 'static,
) -> Option<Answer<Option<PathBuf>>> {
    if !is_with_pad(tree) {
        return Some(tree.resource_mut::<System>()?.pick_folder(dialog));
    }
    let chooser = folder_chooser(&dialog.title);
    let chooser = match &dialog.folder {
        Some(folder) => chooser.folder(folder),
        None => chooser,
    };
    chooser
        .on_choose(move |tree, _, folder| then(tree, folder))
        .open(tree);
    None
}

/// Whether the player holds a gamepad.
pub fn is_with_pad(tree: &Tree) -> bool {
    let input = tree.resource::<Input>();
    input.is_some_and(|input| input.last_used().is_pad())
}
