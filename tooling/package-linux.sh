#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Builds the portable Linux release tarball of Cotoroid (ADR-0061 amendment 5).
#
# Usage:
#   tooling/package-linux.sh [--version 0.1.0] [--godot /path/to/godot4] [--out target/package-linux] [--trial] [--skip-build]
#
# Without --trial it packs only a clean checkout of the tag v<version>.
# Tested by tooling/package-linux-test.sh.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage: tooling/package-linux.sh [options]

Options:
  --version <semver>   Release version (default: workspace version in Cargo.toml)
  --godot <path>       Path to Godot 4.8+ Linux binary (default: GODOT_BIN / GODOT / PATH)
  --out <dir>          Output folder (default: target/package-linux)
  --trial              Allow uncommitted files and a commit without the tag; the package says so
  --skip-build         Reuse existing target/release binaries instead of running cargo build (needs --trial)
  -h, --help           Show this help
EOF
}

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=tooling/lab-root.sh
. "$repo_root/tooling/lab-root.sh"
project_dir="$repo_root/frontends/godot"
out_dir="target/package-linux"
version=""
godot_bin="${GODOT_BIN:-${GODOT:-}}"
skip_build=0
trial=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --version)
      version="${2:-}"
      shift 2
      ;;
    --godot)
      godot_bin="${2:-}"
      shift 2
      ;;
    --out)
      out_dir="${2:-}"
      shift 2
      ;;
    --trial)
      trial=1
      shift
      ;;
    --skip-build)
      skip_build=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "package-linux: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ -z "$version" ]; then
  version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$repo_root/Cargo.toml" | head -n 1)"
fi
if ! printf '%s\n' "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'; then
  echo "package-linux: invalid semver version '$version'" >&2
  exit 2
fi

case "$out_dir" in
  /*) out_abs="$out_dir" ;;
  *) out_abs="$repo_root/$out_dir" ;;
esac
stage="$out_abs/stage/Cotoroid-$version-linux-x86_64"

# What is built: written into the package as BUILD.txt, so that it can be traced to its source.
tag="v$version"
head="$(git -C "$repo_root" rev-parse HEAD)"
tagged="$(git -C "$repo_root" rev-parse --verify --quiet "refs/tags/$tag^{commit}" || true)"
tree=clean
if [ -n "$(git -C "$repo_root" status --porcelain --untracked-files=normal)" ]; then
  tree=changed
fi
if [ "$trial" = 0 ]; then
  refuse() {
    echo "package-linux: $1 A release is built from a clean checkout of its tag; --trial builds a package to try." >&2
    exit 1
  }
  [ "$skip_build" = 0 ] || refuse "--skip-build packs binaries that may be of another commit."
  [ "$tree" = clean ] || refuse "the checkout has uncommitted or untracked files."
  [ -n "$tagged" ] || refuse "there is no tag $tag."
  [ "$tagged" = "$head" ] || refuse "the tag $tag is commit $tagged, not HEAD ($head)."
fi
[ "$tagged" = "$head" ] || tag=none
binaries=built
[ "$skip_build" = 0 ] || binaries=reused

step() {
  printf '\n==> %s\n' "$1"
}

find_godot() {
  if [ -n "$godot_bin" ]; then
    if [ -f "$godot_bin" ]; then
      printf '%s\n' "$godot_bin"
      return 0
    fi
    command -v "$godot_bin" 2>/dev/null && return 0
    return 1
  fi
  # A configured lab only (tooling/lab-root.sh): a checkout is never a lab.
  local lab=""
  lab="$(configured_lab_root "$repo_root")" || lab=""
  local cand=""
  if [ -n "$lab" ] && [ -d "$lab/tools/godot" ]; then
    cand="$(find "$lab/tools/godot" -maxdepth 2 -type f -executable \
      \( -iname 'godot*' ! -iname '*.exe' ! -iname '*.zip' ! -iname '*.pck' ! -iname '*.tpz' ! -iname '*.so' ! -iname '*.dll' \) \
      2>/dev/null | sort | tail -n 1 || true)"
  fi
  if [ -n "$cand" ]; then
    printf '%s\n' "$cand"
    return 0
  fi
  command -v godot4 2>/dev/null || command -v godot 2>/dev/null || return 1
}

if ! godot_resolved="$(find_godot)" || [ ! -x "$godot_resolved" ]; then
  echo "package-linux: Godot 4.8+ Linux binary not found; pass --godot or set GODOT_BIN." >&2
  exit 1
fi

step "Checking Godot export template"
version_line="$("$godot_resolved" --version 2>/dev/null | head -n 1 || true)"
if printf '%s\n' "$version_line" | grep -Eq '^[0-9]+\.[0-9]+(\.[0-9]+)?\.(stable|rc[0-9]*|beta[0-9]*|alpha[0-9]*|dev[0-9]*)'; then
  template_folder="$(printf '%s\n' "$version_line" | sed -E 's/^([0-9]+\.[0-9]+(\.[0-9]+)?\.(stable|rc[0-9]*|beta[0-9]*|alpha[0-9]*|dev[0-9]*)).*/\1/')"
  xdg_data="${XDG_DATA_HOME:-$HOME/.local/share}"
  template_bin="$xdg_data/godot/export_templates/$template_folder/linux_release.x86_64"
  if [ ! -f "$template_bin" ]; then
    echo "package-linux: missing Godot Linux export template at $template_bin" >&2
    echo "Install export templates in Godot (Editor > Manage Export Templates) for $template_folder." >&2
    exit 1
  fi
else
  echo "package-linux: warning: could not parse Godot version from '$version_line'" >&2
fi

if [ "$skip_build" = 0 ]; then
  step "Building release cotoroid-godot and cotoroid-cli"
  # The compiler writes source paths into the binaries (panic messages), and they
  # start with the builder's home folder. Each root gets a neutral name; the check
  # before packing refuses any that is left. The last matching prefix wins. The
  # encoded form, separated by 0x1F, allows spaces in a path.
  sep=$'\x1f'
  flags="--remap-path-prefix=$HOME=home"
  flags+="$sep--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"
  flags+="$sep--remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=rustup"
  flags+="$sep--remap-path-prefix=$repo_root=cotoroid"
  (cd "$repo_root" && CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --release -p cotoroid-godot -p cotoroid-cli)
fi

release_dir="$repo_root/target/release"
so_file="$release_dir/libcotoroid_godot.so"
cli_bin="$release_dir/cotoroid-cli"
identities_file="$repo_root/config/install-identities.toml"
icon_png="$project_dir/brand/icon.png"
license_file="$repo_root/LICENSE"
cmudict_license="$repo_root/crates/cotoroid-frontend/data/cmudict-LICENSE.txt"
readme_file="$repo_root/README.md"

for req in "$so_file" "$cli_bin" "$identities_file" "$icon_png" "$license_file" "$cmudict_license" "$readme_file"; do
  if [ ! -f "$req" ]; then
    echo "package-linux: missing required file: $req" >&2
    exit 1
  fi
done

rm -rf "$stage"
mkdir -p "$stage"

project_file="$project_dir/project.godot"
project_backup="$project_file.package-backup"
if [ -f "$project_backup" ]; then
  mv -f "$project_backup" "$project_file"
fi

restore_project() {
  if [ -f "$project_backup" ]; then
    mv -f "$project_backup" "$project_file"
  fi
}
trap restore_project EXIT

step "Exporting Godot project with the Linux preset ($version)"
cp -f "$project_file" "$project_backup"
if grep -q '^config/version=' "$project_file"; then
  sed -i -E "s|^config/version=.*$|config/version=\"$version\"|" "$project_file"
else
  awk -v ver="config/version=\"$version\"" '
    /^config\/name=/ && !done { print; print ver; done=1; next }
    { print }
  ' "$project_backup" > "$project_file"
fi

"$godot_resolved" --headless --path "$project_dir" --export-release "Linux" "$stage/cotoroid"
restore_project

if [ ! -f "$stage/cotoroid" ] || [ ! -f "$stage/cotoroid.pck" ]; then
  echo "package-linux: Godot export did not produce cotoroid and cotoroid.pck in $stage" >&2
  exit 1
fi
chmod +x "$stage/cotoroid"

step "Staging engine binaries, config, and desktop integration"
cp -f "$so_file" "$stage/libcotoroid_godot.so"
cp -f "$cli_bin" "$stage/cotoroid-cli"
chmod +x "$stage/cotoroid-cli"
mkdir -p "$stage/config"
cp -f "$identities_file" "$stage/config/install-identities.toml"
cp -f "$license_file" "$stage/LICENSE"
cp -f "$cmudict_license" "$stage/LICENSE-cmudict.txt"
cp -f "$readme_file" "$stage/README.md"
if [ "$(git -C "$repo_root" rev-parse HEAD)" != "$head" ]; then
  echo "package-linux: the checkout moved to another commit during the build." >&2
  exit 1
fi
printf 'version %s\ncommit %s\ntag %s\ntree %s\nbinaries %s\n' \
  "$version" "$head" "$tag" "$tree" "$binaries" > "$stage/BUILD.txt"

step "Building the archive tool for .7z and .rar mods"
"$repo_root/tooling/build-bsdtar.sh" "$stage/tools"

step "Baking smoke flipbooks"
smoke_out="$out_abs/fx-smoke"
"$cli_bin" assets smoke-bake --out "$smoke_out"
if [ ! -f "$smoke_out/stamp.json" ]; then
  echo "package-linux: smoke-bake wrote no stamp.json in $smoke_out" >&2
  exit 1
fi
rm -rf "$stage/fx-smoke"
cp -R "$smoke_out" "$stage/fx-smoke"

mkdir -p "$stage/share/icons/hicolor/256x256/apps" "$stage/share/applications"
cp -f "$icon_png" "$stage/share/icons/hicolor/256x256/apps/cotoroid.png"

cat > "$stage/share/applications/cotoroid.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Cotoroid
Comment=Headless-core runtime for Star Wars: Knights of the Old Republic I
Exec=cotoroid
Icon=cotoroid
Terminal=false
Categories=Game;RolePlaying;
EOF

cat > "$stage/install-desktop.sh" <<'EOF'
#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Installs or removes a user-local .desktop launcher and icon for this extracted Cotoroid folder.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
app_dir="$data_home/applications"
icon_dir="$data_home/icons/hicolor/256x256/apps"

if [ "${1:-}" = "--uninstall" ]; then
  rm -f "$app_dir/cotoroid.desktop" "$icon_dir/cotoroid.png"
  echo "Removed Cotoroid desktop entry and icon."
  exit 0
fi

mkdir -p "$app_dir" "$icon_dir"
cp -f "$here/share/icons/hicolor/256x256/apps/cotoroid.png" "$icon_dir/cotoroid.png"
sed "s|^Exec=.*|Exec=\"$here/cotoroid\"|" "$here/share/applications/cotoroid.desktop" > "$app_dir/cotoroid.desktop"
echo "Installed Cotoroid launcher to $app_dir/cotoroid.desktop"
EOF
chmod +x "$stage/install-desktop.sh"

step "Checking staged files for game or save content (AGENTS.md rule 1)"
offending="$(find "$stage" -type f -regextype posix-extended -iregex '.*\.(bif|key|tlk|rim|mod|erf|sav|tpc|ncs|mdl|mdx|wav|mp3|2da|gff|cotsav|txi|tga|nss)$' | head -n 5 || true)"
if [ -n "$offending" ]; then
  echo "package-linux: game or save content found in stage:" >&2
  printf '%s\n' "$offending" >&2
  exit 1
fi
for path in "$HOME" "${CARGO_HOME:-$HOME/.cargo}" "${RUSTUP_HOME:-$HOME/.rustup}" "$repo_root"; do
  if named="$(grep -rlaF -- "$path/" "$stage")"; then
    echo "package-linux: these files contain a path of this computer:" >&2
    printf '%s\n' "$named" >&2
    exit 1
  fi
done
(cd "$repo_root" && "$cli_bin" leak-check)

step "Writing release tarball and checksum"
tarball="$out_abs/Cotoroid-$version-linux-x86_64.tar.gz"
# Without the name and number of whoever builds it, which tar would write beside every file.
tar --owner=0 --group=0 --numeric-owner -cf - -C "$(dirname "$stage")" "$(basename "$stage")" | gzip -n > "$tarball"
(cd "$out_abs" && sha256sum "$(basename "$tarball")" > "$(basename "$tarball").sha256")
printf 'Packaged: %s\nChecksum: %s.sha256\n' "$tarball" "$tarball"
