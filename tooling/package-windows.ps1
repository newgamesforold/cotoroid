# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Builds the Windows installer of Cotoroid (ADR-0061 amendment 2, specs/installer.md section 2).

.DESCRIPTION
    Steps, each failing loudly:
      a. finds the Inno Setup compiler (ISCC.exe); never installs it;
      b. builds the release gdext DLL and CLI with a statically linked C runtime;
      c. exports frontends/godot with the "Windows Desktop" preset as Cotoroid.exe, with the
         release version and file details stamped into the preset for the export (restored after);
      d. stages the engine only (no game, K1CP, mod or private/ content), plus the smoke
         flipbooks, which the release CLI bakes from no game content (ADR-0004 section 30);
      e. draws the wizard images from frontends/godot/brand (installer\make-wizard-art.ps1) and
         compiles tooling/installer/cotoroid.iss into Cotoroid-<version>-Setup.exe;
      f. with -Upload, writes a source archive of the release tag and SHA256SUMS.txt, signs the list
         with the release key (-ReleaseKey, ADR-0061 amendment 7), checks the signature against the key
         built into this build's CLI, and creates
         a GitHub release on that tag with gh. Before the build it refuses a dirty tree, a missing
         tag v<version> or one that is not HEAD, a checkout with no remote at github.com/<Repo>,
         and a HEAD that tracks private material (prompts/, docs/reviews/ and the like). # pointer-scan: allow

    Nothing is installed by this script. Export templates, Inno Setup and the signing
    certificate are the owner's to install (docs/RELEASING.md).

.PARAMETER Version
    Semantic version of the release, for example 0.4.0.

.PARAMETER GodotExe
    Path to the Godot 4 editor executable. Defaults to the GODOT environment variable.

.PARAMETER IsccExe
    Path to ISCC.exe. Defaults to the ISCC environment variable, then ISCC on PATH, then the
    usual Inno Setup 6 folders.

.PARAMETER OutDir
    Output folder, relative to the repository root unless absolute. Default target\package.

.PARAMETER SignCommand
    A sign command for Inno Setup's SignTool, with $f for the file to sign, for example
    'signtool.exe sign /fd sha256 /a $f'. Signs the setup and the uninstaller. Not printed.

.PARAMETER Upload
    Create a GitHub release with gh and attach the installer and the source archive.

.PARAMETER Repo
    The PUBLIC repository as owner/name. Required with -Upload. This checkout must have it as a
    remote: releases are uploaded only from a checkout of the public repository.

.PARAMETER LinuxPackage
    With -Upload: the Linux tarball from tooling/package-linux.sh, built from the same tag, to
    attach to the same release.

.PARAMETER ReleaseKey
    With -Upload: the secret release key file (cotoroid-cli release keygen), kept outside every
    checkout. SHA256SUMS.txt is signed with it as SHA256SUMS.txt.sig; the game installs an update
    only when that signature matches the public key in config/release-key.pub.

.EXAMPLE
    $env:GODOT = 'C:\Tools\Godot\Godot_v4.8-stable_win64.exe'
    tooling\package-windows.ps1 -Version 0.4.0
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')]
    [string]$Version,

    [string]$GodotExe = $env:GODOT,

    [string]$IsccExe = $env:ISCC,

    [string]$OutDir = 'target\package',

    [string]$SignCommand,

    [switch]$Upload,

    [string]$Repo,

    [string]$LinuxPackage,

    [string]$ReleaseKey
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$projectDir = Join-Path $repoRoot 'frontends\godot'
$issFile = Join-Path $PSScriptRoot 'installer\cotoroid.iss'
if ([System.IO.Path]::IsPathRooted($OutDir)) {
    $outAbs = [System.IO.Path]::GetFullPath($OutDir)
} else {
    $outAbs = [System.IO.Path]::GetFullPath((Join-Path $repoRoot $OutDir))
}
$stage = Join-Path $outAbs 'stage'

# Windows file details of Cotoroid.exe and of the setup. A Windows version is four numbers, so a
# pre-release suffix (0.4.0-rc1) is dropped there and kept in the product name and file names.
# Cotoroid is a fan project: no Lucasfilm, BioWare or Disney name goes into these fields.
$numericVersion = ($Version -replace '-.*$', '') + '.0'
$publisher = 'newgamesforold'
$copyright = 'Copyright (C) 2026 the Cotoroid contributors. Free software under the GNU GPL v3 or later.'
$exeDetails = [ordered]@{
    file_version     = $numericVersion
    product_version  = $numericVersion
    file_description = 'Cotoroid'
    product_name     = 'Cotoroid'
    company_name     = $publisher
    copyright        = $copyright
    trademarks       = ''
}

function Write-Step([string]$Message) {
    Write-Host ''
    Write-Host "==> $Message" -ForegroundColor Cyan
}

function Stop-Package([string]$Message) {
    throw "package-windows: $Message"
}

# Fail before the long build if the upload cannot succeed, or would publish the wrong thing. The
# package is built from the working tree and the source archive from the tag, so an upload needs a
# clean tree whose HEAD is the release tag, in the public repository itself.
if ($Upload) {
    if (-not $Repo) { Stop-Package '-Upload needs -Repo owner/name (the PUBLIC repository).' }
    if ($Repo -notmatch '^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$') { Stop-Package "-Repo must be owner/name, not '$Repo'." }
    if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Stop-Package '-Upload needs the GitHub CLI (gh) on PATH.' }
    if (-not (Get-Command uv -ErrorAction SilentlyContinue)) { Stop-Package '-Upload needs uv on PATH, for tooling\check-release.py.' }
    if ($LinuxPackage -and -not (Test-Path -LiteralPath $LinuxPackage -PathType Leaf)) {
        Stop-Package "-LinuxPackage not found: $LinuxPackage"
    }
    if ($LinuxPackage -and (Split-Path -Leaf $LinuxPackage) -ne "Cotoroid-$Version-linux-x86_64.tar.gz") {
        Stop-Package "-LinuxPackage must be Cotoroid-$Version-linux-x86_64.tar.gz: the game's updater looks for that name."
    }
    # Updates (ADR-0061 amendment 7): every release is signed, and the build must carry the key that checks it.
    if (-not $ReleaseKey) { Stop-Package '-Upload needs -ReleaseKey, the secret release key file (cotoroid-cli release keygen).' }
    if (-not (Test-Path -LiteralPath $ReleaseKey -PathType Leaf)) { Stop-Package "-ReleaseKey not found: $ReleaseKey" }
    $publicKeyText = Get-Content -LiteralPath (Join-Path $repoRoot 'config\release-key.pub') | Where-Object { $_ -notmatch '^\s*(#|$)' } | Select-Object -First 1
    if (-not $publicKeyText -or $publicKeyText.Trim() -eq 'none') {
        Stop-Package 'config/release-key.pub holds no key, so this build could never check an update. Put the public key there first.'
    }

    # Clean tree: what is built is exactly what is tagged.
    $dirty = & git -C $repoRoot status --porcelain --untracked-files=normal
    if ($LASTEXITCODE -ne 0) { Stop-Package 'git status failed.' }
    if ($dirty) { Stop-Package 'The working tree has uncommitted or untracked files. Commit or remove them; an upload is built from a clean tree only.' }

    # The release tag exists here and names HEAD.
    $tag = "v$Version"
    $head = (& git -C $repoRoot rev-parse HEAD).Trim()
    $tagged = (& git -C $repoRoot rev-parse --verify --quiet "refs/tags/$tag^{commit}")
    if (-not $tagged) { Stop-Package "No local tag $tag. Tag the release commit first: git tag -a $tag -m 'Cotoroid $Version'." }
    if ($tagged.Trim() -ne $head) { Stop-Package "Tag $tag names $($tagged.Trim()), not HEAD ($head). Check out the tagged commit." }

    # This checkout is the public repository: one of its remotes is github.com/<Repo>.
    $remoteUrls = @(& git -C $repoRoot remote | ForEach-Object { & git -C $repoRoot remote get-url $_ })
    $repoPattern = '(?i)github\.com[:/]' + [regex]::Escape($Repo) + '(\.git)?/?$'
    if (-not ($remoteUrls | Where-Object { $_ -match $repoPattern })) {
        Stop-Package "No remote of this checkout is github.com/$Repo. Upload only from a checkout of the public repository."
    }

    # Nothing that stays private is tracked (docs/RELEASING.md, "What never ships").
    $privatePaths = @('prompts', 'docs/reviews', 'docs/research-requests', 'docs/IN_GAME_TESTS.md', 'private') # pointer-scan: allow
    $tracked = & git -C $repoRoot ls-tree -r --name-only HEAD -- @privatePaths
    if ($tracked) {
        $first = ($tracked | Select-Object -First 3) -join ', '
        Stop-Package "HEAD tracks private material ($first ...). This is not the public repository."
    }
}

# What is built: written into the package as BUILD.txt, so that it can be traced to its source.
$buildCommit = & git -C $repoRoot rev-parse HEAD
if ($LASTEXITCODE -ne 0) { Stop-Package 'git rev-parse HEAD failed.' }
$buildTag = 'none'
if ((& git -C $repoRoot rev-parse --verify --quiet "refs/tags/v$Version^{commit}") -eq $buildCommit) { $buildTag = "v$Version" }
$buildTree = if (& git -C $repoRoot status --porcelain --untracked-files=normal) { 'changed' } else { 'clean' }

# a. Inno Setup compiler
Write-Step 'Finding the Inno Setup compiler'
if (-not $IsccExe) {
    $onPath = Get-Command ISCC -ErrorAction SilentlyContinue
    if ($onPath) {
        $IsccExe = $onPath.Source
    } else {
        $IsccExe = @(
            (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
            (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe'),
            (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe')
        ) | Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) } | Select-Object -First 1
    }
}
if (-not $IsccExe -or -not (Test-Path -LiteralPath $IsccExe -PathType Leaf)) {
    Stop-Package ("Inno Setup 6 is not installed. Install it yourself (the owner's step, AGENTS.md rule 10):" +
        ' winget install JRSoftware.InnoSetup --scope user, or pass -IsccExe.')
}
Write-Host "ISCC: $IsccExe"

# b. release build, static C runtime, for this process only
Write-Step 'Building release cotoroid-godot and cotoroid-cli (static C runtime)'
# The compiler writes source paths into the binaries (panic messages), and they start with the
# builder's user folder. Each root gets a neutral name; step d checks that none is left.
$userHome = [Environment]::GetFolderPath('UserProfile')
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $userHome '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $userHome '.rustup' }
# The last matching prefix wins, so the user folder comes first.
$packageRustflags = @(
    '-Ctarget-feature=+crt-static',
    "--remap-path-prefix=$userHome=home",
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$rustupHome=rustup",
    "--remap-path-prefix=$repoRoot=cotoroid",
    '-Clink-arg=/PDBALTPATH:%_PDB%'
)
# The encoded form, separated by 0x1F, allows spaces in a path; cargo prefers it to RUSTFLAGS.
$previousRustflags = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location $repoRoot
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $packageRustflags -join [char]0x1F
    & cargo build --release -p cotoroid-godot -p cotoroid-cli
    if ($LASTEXITCODE -ne 0) { Stop-Package "cargo build failed (exit $LASTEXITCODE)." }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previousRustflags
    Pop-Location
}

# c. Godot export
Write-Step 'Exporting the Godot project with the "Windows Desktop" preset'
if (-not $GodotExe) { Stop-Package 'No Godot editor: pass -GodotExe or set the GODOT environment variable.' }
if (-not (Test-Path -LiteralPath $GodotExe -PathType Leaf)) { Stop-Package "Godot editor not found at $GodotExe." }

$versionLine = (& $GodotExe --version 2>$null | Select-Object -First 1)
if ($versionLine -match '^(\d+\.\d+(?:\.\d+)?)\.(stable|rc\d*|beta\d*|alpha\d*|dev\d*)') {
    $templateFolder = "$($Matches[1]).$($Matches[2])"
    $templateExe = Join-Path $env:APPDATA "Godot\export_templates\$templateFolder\windows_release_x86_64.exe"
    if (-not (Test-Path -LiteralPath $templateExe -PathType Leaf)) {
        Stop-Package ("Export templates for Godot $templateFolder are missing (expected $templateExe)." +
            " Install them from the Godot editor: Editor > Manage Export Templates. This is the owner's step.")
    }
} else {
    Write-Warning "Could not read the Godot version from '$versionLine'; the export will report a missing template if there is one."
}

if (Test-Path -LiteralPath $stage) {
    $stageFull = [System.IO.Path]::GetFullPath($stage)
    if (-not $stageFull.StartsWith($outAbs, [System.StringComparison]::OrdinalIgnoreCase)) {
        Stop-Package "Refusing to clear a stage folder outside the output folder: $stageFull"
    }
    Remove-Item -LiteralPath $stageFull -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# Stamp the release version and the file details into the exported exe. Godot reads them only
# from export_presets.cfg, so the preset is rewritten for the export and restored afterwards;
# a copy left by an interrupted run is restored first.
$presetFile = Join-Path $projectDir 'export_presets.cfg'
$presetBackup = "$presetFile.package-backup"
if (Test-Path -LiteralPath $presetBackup) {
    Write-Warning 'Restoring export_presets.cfg from a previous interrupted package run.'
    Move-Item -LiteralPath $presetBackup -Destination $presetFile -Force
}
$presetText = [System.IO.File]::ReadAllText($presetFile)
$stamped = $presetText
foreach ($field in $exeDetails.GetEnumerator()) {
    $pattern = '(?m)^application/' + [regex]::Escape($field.Key) + '=.*$'
    if ($stamped -notmatch $pattern) { Stop-Package "export_presets.cfg has no application/$($field.Key) line." }
    $value = $field.Value.Replace('\', '\\').Replace('"', '\"')
    $stamped = [regex]::Replace($stamped, $pattern, "application/$($field.Key)=`"$value`"")
}
# The release version also goes into project.godot as application/config/version, which the main
# menu shows ("Cotoroid 0.4.0"; a checkout without it shows "dev"). Restored the same way.
$projectFile = Join-Path $projectDir 'project.godot'
$projectBackup = "$projectFile.package-backup"
if (Test-Path -LiteralPath $projectBackup) {
    Write-Warning 'Restoring project.godot from a previous interrupted package run.'
    Move-Item -LiteralPath $projectBackup -Destination $projectFile -Force
}
$projectText = [System.IO.File]::ReadAllText($projectFile)
$configVersionLine = "config/version=`"$Version`""
if ($projectText -match '(?m)^config/version=.*$') {
    $projectStamped = [regex]::Replace($projectText, '(?m)^config/version=.*$', $configVersionLine)
} elseif ($projectText -match '(?m)^config/name=.*$') {
    $projectStamped = [regex]::Replace($projectText, '(?m)^(config/name=.*)$', "`$1`n$configVersionLine")
} else {
    Stop-Package 'project.godot has no application config/name line to put the version after.'
}
$exeOut = Join-Path $stage 'Cotoroid.exe'
Copy-Item -LiteralPath $presetFile -Destination $presetBackup
Copy-Item -LiteralPath $projectFile -Destination $projectBackup
try {
    [System.IO.File]::WriteAllText($presetFile, $stamped)
    [System.IO.File]::WriteAllText($projectFile, $projectStamped)
    & $GodotExe --headless --path $projectDir --export-release 'Windows Desktop' $exeOut
} finally {
    Move-Item -LiteralPath $presetBackup -Destination $presetFile -Force
    Move-Item -LiteralPath $projectBackup -Destination $projectFile -Force
}
if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exeOut)) {
    Stop-Package "Godot export failed (exit $LASTEXITCODE). Read the Godot output above; a missing template is the usual cause."
}
if (-not (Test-Path -LiteralPath (Join-Path $stage 'Cotoroid.pck'))) {
    Stop-Package 'Godot did not write Cotoroid.pck next to Cotoroid.exe (binary_format/embed_pck must be false).'
}
# The exporter drops the icon Godot opens its window with; without it the taskbar shows a generic one.
& (Join-Path $PSScriptRoot 'installer\add-window-icon.ps1') -Exe $exeOut -IconFile (Join-Path $projectDir 'brand\icon.ico')

# d. stage the engine only
Write-Step 'Staging the engine files'
$releaseDir = Join-Path $repoRoot 'target\release'

$dll = Join-Path $releaseDir 'cotoroid_godot.dll'
$cli = Join-Path $releaseDir 'cotoroid-cli.exe'
$icon = Join-Path $projectDir 'brand\icon.ico'
$identities = Join-Path $repoRoot 'config\install-identities.toml'
$license = Join-Path $repoRoot 'LICENSE'
$readme = Join-Path $repoRoot 'README.md'
$cmudictLicense = Join-Path $repoRoot 'crates\cotoroid-frontend\data\cmudict-LICENSE.txt'

foreach ($required in @($dll, $cli, $icon, $identities, $license, $readme, $cmudictLicense, $issFile)) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        Stop-Package "Missing staging input: $required"
    }
}

# Godot's export copies the GDExtension library beside the exe; copying it again keeps the stage complete if it did not.
Copy-Item -LiteralPath $dll -Destination (Join-Path $stage 'cotoroid_godot.dll')
Copy-Item -LiteralPath $cli -Destination (Join-Path $stage 'cotoroid-cli.exe')
New-Item -ItemType Directory -Force -Path (Join-Path $stage 'config') | Out-Null
Copy-Item -LiteralPath $identities -Destination (Join-Path $stage 'config\install-identities.toml')
Copy-Item -LiteralPath $license -Destination (Join-Path $stage 'LICENSE.txt')
Copy-Item -LiteralPath $readme -Destination (Join-Path $stage 'README.txt')
Copy-Item -LiteralPath $cmudictLicense -Destination (Join-Path $stage 'LICENSE-cmudict.txt')
if ((& git -C $repoRoot rev-parse HEAD) -ne $buildCommit) { Stop-Package 'The checkout moved to another commit during the build.' }
[System.IO.File]::WriteAllText((Join-Path $stage 'BUILD.txt'),
    "version $Version`ncommit $buildCommit`ntag $buildTag`ntree $buildTree`nbinaries built`n")

# The smoke flipbooks: baked by our own code from no game content, byte-identical every run, so they
# ship with the engine and a first run does not bake them (measured). Baked
# into a folder beside the stage, which the next package reuses while the baker version is unchanged.
Write-Step 'Baking the smoke flipbooks'
$smokeOut = Join-Path $outAbs 'fx-smoke'
& $cli assets smoke-bake --out $smokeOut
if ($LASTEXITCODE -ne 0) { Stop-Package "smoke-bake failed (exit $LASTEXITCODE)." }
if (-not (Test-Path -LiteralPath (Join-Path $smokeOut 'stamp.json') -PathType Leaf)) {
    Stop-Package "smoke-bake wrote no stamp.json in $smokeOut"
}
Copy-Item -LiteralPath $smokeOut -Destination (Join-Path $stage 'fx-smoke') -Recurse

# Refuse game, K1CP or save content in the stage (AGENTS.md hard rule 1).
$bannedExtensions = @('.bif', '.key', '.tlk', '.rim', '.mod', '.erf', '.sav', '.tpc', '.ncs', '.mdl',
    '.mdx', '.wav', '.mp3', '.2da', '.gff', '.cotsav', '.txi', '.tga', '.nss')
$offending = Get-ChildItem -LiteralPath $stage -Recurse -File |
    Where-Object { $bannedExtensions -contains $_.Extension.ToLowerInvariant() }
if ($offending) {
    $names = ($offending | Select-Object -First 5 | ForEach-Object { $_.Name }) -join ', '
    Stop-Package "Game or save content found in the stage ($($offending.Count) file(s), e.g. $names). Nothing was packed."
}

# Refuse a file that names the builder's folders, as text or as UTF-16, with either slash.
$buildPaths = @($userHome, $cargoHome, $rustupHome, $repoRoot) | Select-Object -Unique
$needles = foreach ($path in $buildPaths) {
    foreach ($form in @($path, $path.Replace('\', '/'), $path.Replace('\', '\\')) | Select-Object -Unique) {
        $form
        ($form.ToCharArray() -join "`0")
    }
}
$latin1 = [System.Text.Encoding]::GetEncoding(28591)
foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
    $text = $latin1.GetString([System.IO.File]::ReadAllBytes($file.FullName))
    foreach ($needle in $needles) {
        if ($text.IndexOf($needle, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
            Stop-Package "$($file.Name) contains a path of this computer (the user, cargo, rustup or checkout folder). Nothing was packed."
        }
    }
}

Write-Host "Stage: $stage"

# e. Inno Setup
Write-Step 'Drawing the wizard images from frontends/godot/brand'
$artDir = Join-Path $outAbs 'wizard-art'
$art = & (Join-Path $PSScriptRoot 'installer\make-wizard-art.ps1') -BrandDir (Join-Path $projectDir 'brand') -OutDir $artDir
if (-not $art -or -not $art.Large -or -not $art.Small) { Stop-Package 'make-wizard-art.ps1 returned no images.' }

Write-Step 'Compiling the installer with Inno Setup'
$isccArgs = @(
    '/Qp',
    "/DAppVersion=$Version",
    "/DAppNumericVersion=$numericVersion",
    "/DAppPublisher=$publisher",
    "/DAppCopyright=$copyright",
    "/DStageDir=$stage",
    "/DOutputDir=$outAbs",
    "/DIconFile=$icon",
    "/DWizardImages=$($art.Large)",
    "/DWizardSmallImages=$($art.Small)"
)
if ($SignCommand) { $isccArgs += @('/DSignTool=cotoroid', "/Scotoroid=$SignCommand") }
& $IsccExe @isccArgs $issFile
if ($LASTEXITCODE -ne 0) { Stop-Package "ISCC failed (exit $LASTEXITCODE)." }
$setupExe = Join-Path $outAbs "Cotoroid-$Version-Setup.exe"
if (-not (Test-Path -LiteralPath $setupExe -PathType Leaf)) { Stop-Package "ISCC did not write $setupExe." }

# f. source archive and upload
if ($Upload) {
    Write-Step 'Writing the source archive (GPL source offer)'
    $sourceZip = Join-Path $outAbs "cotoroid-$Version-source.zip"
    if (Test-Path -LiteralPath $sourceZip) { Remove-Item -LiteralPath $sourceZip -Force }
    # The build must not have changed the tree (the export restores its two files).
    if (& git -C $repoRoot status --porcelain --untracked-files=no) {
        Stop-Package 'The build changed tracked files, so the package may not match the tag. Nothing was uploaded.'
    }
    & git -C $repoRoot archive --format=zip --prefix="cotoroid-$Version/" -o $sourceZip "refs/tags/$tag"
    if ($LASTEXITCODE -ne 0) { Stop-Package "git archive failed (exit $LASTEXITCODE)." }

    $assets = @($setupExe, $sourceZip)
    if ($LinuxPackage) { $assets += (Resolve-Path -LiteralPath $LinuxPackage).Path }
    $sums = Join-Path $outAbs 'SHA256SUMS.txt'
    # LF line ends: `sha256sum -c` on Linux takes a CR for part of the file name.
    $lines = $assets | ForEach-Object {
        "{0}  {1}`n" -f (Get-FileHash -Algorithm SHA256 -LiteralPath $_).Hash.ToLowerInvariant(), (Split-Path -Leaf $_)
    }
    [System.IO.File]::WriteAllText($sums, -join $lines)
    $assets += $sums

    Write-Step 'Signing SHA256SUMS.txt with the release key'
    & $cli release sign $sums --key $ReleaseKey
    if ($LASTEXITCODE -ne 0) { Stop-Package "cotoroid-cli release sign failed (exit $LASTEXITCODE)." }
    # The same check the game makes, with the key built into this build: a mismatch is never published.
    & $cli release verify $sums
    if ($LASTEXITCODE -ne 0) { Stop-Package 'The signature does not match config/release-key.pub: -ReleaseKey is not the release key. Nothing was uploaded.' }
    $assets += "$sums.sig"

    Write-Step 'Checking the files of the release'
    $releaseDir = Join-Path $outAbs 'release'
    if (Test-Path -LiteralPath $releaseDir) { Remove-Item -LiteralPath $releaseDir -Recurse -Force }
    New-Item -ItemType Directory -Path $releaseDir | Out-Null
    Copy-Item -LiteralPath $assets -Destination $releaseDir
    & uv run --script (Join-Path $repoRoot 'tooling\check-release.py') $releaseDir --stage $stage
    if ($LASTEXITCODE -ne 0) { Stop-Package 'The release holds something that must not be published. Nothing was uploaded.' }

    Write-Step 'Creating the GitHub release with gh'
    $notes = "Cotoroid $Version, built from tag $tag ($head). Needs your own copy of Star Wars: Knights of the Old Republic. " +
        'The packages are not code-signed, so Windows SmartScreen asks before the installer runs. ' +
        'Cotoroid is a fan project, not affiliated with or endorsed by Lucasfilm, Disney, BioWare, Aspyr or EA.'
    # --verify-tag: never let GitHub create the tag at some other commit.
    & gh release create $tag @assets --repo $Repo --verify-tag --title "Cotoroid $Version" --notes $notes
    if ($LASTEXITCODE -ne 0) { Stop-Package "gh release create failed (exit $LASTEXITCODE). Push the tag first: git push origin $tag." }
}

Write-Step 'Done'
Get-ChildItem -LiteralPath $outAbs -File | ForEach-Object { Write-Host "  $($_.FullName)" }
