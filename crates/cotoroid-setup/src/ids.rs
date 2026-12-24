// SPDX-License-Identifier: GPL-3.0-or-later
//! Store IDs, registry keys and folder names used to find KotOR I.
//!
//! Medium confidence, not verified in a live runtime (ADR-0061 am. 4). The common folder names are not part of that answer and
//! stay provisional.

use cotoroid_resources::GameId;

/// Steam's app ID for KotOR I.
pub const STEAM_APP_ID: u32 = 32370;

/// Steam's per-user key.
pub const STEAM_USER_KEY: &str = r"Software\Valve\Steam";
/// Value under [`STEAM_USER_KEY`] (HKCU).
pub const STEAM_USER_VALUE: &str = "SteamPath";
/// Steam's machine key (32-bit view).
pub const STEAM_MACHINE_KEY: &str = r"SOFTWARE\WOW6432Node\Valve\Steam";
/// Value under [`STEAM_MACHINE_KEY`] (HKLM).
pub const STEAM_MACHINE_VALUE: &str = "InstallPath";

/// The uninstall key Steam writes for the game (HKLM). The
/// 32-bit view is tried too, see [`STEAM_UNINSTALL_KEYS`].
pub const STEAM_UNINSTALL_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 32370";
/// The uninstall key, native view first and then the 32-bit view (Steam is a
/// 32-bit program; Windows redirects its writes there).
pub const STEAM_UNINSTALL_KEYS: &[&str] = &[
    STEAM_UNINSTALL_KEY,
    r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 32370",
];
/// Value under each of [`STEAM_UNINSTALL_KEYS`]: the game folder.
pub const STEAM_UNINSTALL_VALUE: &str = "InstallLocation";

/// GOG Galaxy's games key (32-bit view); every subkey is a product.
pub const GOG_ROOT_KEY: &str = r"SOFTWARE\WOW6432Node\GOG.com\Games";
/// The same key without `WOW6432Node`.
pub const GOG_ROOT_KEY_NATIVE: &str = r"SOFTWARE\GOG.com\Games";
/// GOG's product id for KotOR I. Looked at first; the other
/// subkeys are still scanned.
pub const GOG_PRODUCT_ID: &str = "1207666283";
/// Value under each GOG product key: the game folder.
pub const GOG_PATH_VALUE: &str = "path";

/// The retail installer's keys (32-bit view first).
pub const RETAIL_KEYS: &[&str] = &[
    r"SOFTWARE\WOW6432Node\BioWare\SW\KOTOR",
    r"SOFTWARE\BioWare\SW\KOTOR",
];
/// Value under each of [`RETAIL_KEYS`].
pub const RETAIL_PATH_VALUE: &str = "Path";

/// Folders under `Program Files` where the stores put the game, backslash
/// separated. Provisional: no folders are known.
pub const COMMON_FOLDER_NAMES: &[&str] = &[
    r"steamapps\common\swkotor",
    r"GOG Games\Star Wars - KotOR",
    r"GOG Galaxy\Games\Star Wars - KotOR",
    r"LucasArts\SWKotOR",
];

/// Folders under `$HOME` probed on Unix/Linux (slash-separated).
pub const UNIX_COMMON_FOLDER_NAMES: &[&str] = &[
    "Games/Heroic/Star Wars - KotOR",
    "Games/Heroic/SWKotOR",
    "Games/Star Wars - KotOR",
    "Games/swkotor",
    "GOG Games/Star Wars - KotOR",
];

/// The program-files folder names tried on every fixed drive, in order.
pub const PROGRAM_FILES_DIRS: &[&str] = &["Program Files (x86)", "Program Files"];

/// Environment variable names for the program-files folders.
pub const PROGRAM_FILES_ENV: &[&str] = &["ProgramFiles(x86)", "ProgramFiles"];

/// The folder of KotOR II's native Steam build that holds the game's files.
pub const STEAM_ASSETS: &str = "steamassets";

/// Optional game-folder children (lowercase) the check reports.
pub const OPTIONAL_FOLDERS: &[&str] = &[
    "override",
    "lips",
    "texturepacks",
    "streammusic",
    "streamwaves",
    "streamsounds",
    "movies",
];

/// The per-game store ids, registry keys and folder names (ADR-0064). The
/// constants above are KotOR I's and stay as they are; [`ids`] is the way to
/// ask for either game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameIds {
    /// Steam's app id.
    pub steam_app_id: u32,
    /// The Steam uninstall keys, native view first.
    pub steam_uninstall_keys: &'static [&'static str],
    /// GOG's product id.
    pub gog_product_id: &'static str,
    /// The retail installer's keys (value [`RETAIL_PATH_VALUE`]).
    pub retail_keys: &'static [&'static str],
    /// Folders under `Program Files`, backslash separated.
    pub common_folder_names: &'static [&'static str],
    /// Folders under `$HOME` on Unix, slash separated.
    pub unix_common_folder_names: &'static [&'static str],
    /// Folders inside the install that may hold the game's files instead of
    /// the install's own top folder (any case).
    pub asset_folders: &'static [&'static str],
    /// Optional game-folder children the check reports.
    pub optional_folders: &'static [&'static str],
    /// The game's executable.
    pub exe: &'static str,
}

const K1_IDS: GameIds = GameIds {
    steam_app_id: STEAM_APP_ID,
    steam_uninstall_keys: STEAM_UNINSTALL_KEYS,
    gog_product_id: GOG_PRODUCT_ID,
    retail_keys: RETAIL_KEYS,
    common_folder_names: COMMON_FOLDER_NAMES,
    unix_common_folder_names: UNIX_COMMON_FOLDER_NAMES,
    asset_folders: &[],
    optional_folders: OPTIONAL_FOLDERS,
    exe: GameId::K1.traits().executable,
};

/// KotOR II. Steam app id and the GOG product id (confirmed on gogdb.org) are
/// firm; everything else is provisional.
const K2_IDS: GameIds = GameIds {
    // Provisional.
    steam_app_id: 208_580,
    // Provisional.
    steam_uninstall_keys: &[
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 208580",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 208580",
    ],
    gog_product_id: "1421404581",
    // Provisional (the second key is a guess).
    retail_keys: &[
        r"SOFTWARE\WOW6432Node\LucasArts\KotOR2",
        r"SOFTWARE\LucasArts\KotOR2",
    ],
    // Provisional.
    common_folder_names: &[
        r"steamapps\common\Knights of the Old Republic II",
        r"GOG Games\Star Wars - KotOR2",
        r"GOG Galaxy\Games\Star Wars - KotOR2",
        r"LucasArts\SWKotOR2",
    ],
    // Provisional.
    unix_common_folder_names: &[
        "Games/Heroic/Star Wars - KotOR2",
        "Games/Star Wars - KotOR2",
        "GOG Games/Star Wars - KotOR2",
    ],
    // Steam's native Linux build, which Steam installs there unless the player
    // picks Proton: the Windows game's files, without its program.
    asset_folders: &[STEAM_ASSETS],
    // Provisional (as KotOR I with `streamvoice`).
    optional_folders: &[
        "override",
        "lips",
        "texturepacks",
        "streammusic",
        "streamvoice",
        "streamsounds",
        "movies",
    ],
    exe: GameId::K2.traits().executable,
};

/// The ids for `game`.
#[must_use]
pub const fn ids(game: GameId) -> &'static GameIds {
    match game {
        GameId::K1 => &K1_IDS,
        GameId::K2 => &K2_IDS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn k1_table_is_the_k1_constants() {
        let k1 = ids(GameId::K1);
        assert_eq!(k1.steam_app_id, STEAM_APP_ID);
        assert_eq!(k1.gog_product_id, GOG_PRODUCT_ID);
        assert_eq!(k1.retail_keys, RETAIL_KEYS);
        assert_eq!(k1.common_folder_names, COMMON_FOLDER_NAMES);
        assert_eq!(k1.unix_common_folder_names, UNIX_COMMON_FOLDER_NAMES);
        assert_eq!(k1.optional_folders, OPTIONAL_FOLDERS);
        assert_eq!(k1.steam_uninstall_keys, STEAM_UNINSTALL_KEYS);
        assert_eq!(k1.exe, "swkotor.exe");
    }

    #[test]
    fn k2_table_names_its_own_ids() {
        let k2 = ids(GameId::K2);
        assert_eq!(k2.steam_app_id, 208_580);
        assert_eq!(k2.gog_product_id, "1421404581");
        assert_eq!(k2.exe, "swkotor2.exe");
        assert!(
            k2.steam_uninstall_keys
                .iter()
                .all(|k| k.ends_with("Steam App 208580"))
        );
        assert!(k2.optional_folders.contains(&"streamvoice"));
        assert!(!k2.optional_folders.contains(&"streamwaves"));
    }
}
