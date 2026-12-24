# SPDX-License-Identifier: GPL-3.0-or-later
<#
.SYNOPSIS
    Gives an exported Cotoroid.exe the icon Godot looks for when it opens its window.

.DESCRIPTION
    Godot 4.8 registers its window with the icon resource named GODOT_ICON and falls back to
    Windows' generic program icon. Its export templates have that resource, but the exporter
    replaces all icons with the project's under another name, so an exported game opens its
    window, and its taskbar button, with the generic icon. The project's icon is set on the
    window only once the first scene has loaded.

    This adds the pictures of an .ico file to the exe once more, as GODOT_ICON, and checks that
    Windows finds them there. Run it before the exe is signed.

.PARAMETER Exe
    The exported exe, changed in place.

.PARAMETER IconFile
    The .ico file, frontends\godot\brand\icon.ico for Cotoroid.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$IconFile
)

$ErrorActionPreference = 'Stop'

$exeFull = (Resolve-Path -LiteralPath $Exe).ProviderPath
$ico = [System.IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $IconFile).ProviderPath)

if (-not ('Cotoroid.WindowIcon' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;

namespace Cotoroid {
    public static class WindowIcon {
        const string Name = "GODOT_ICON";
        const ushort English = 1033;
        // Clear of the exporter's own pictures, which are numbered from 1.
        const int FirstId = 1001;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern IntPtr BeginUpdateResourceW(string file, bool deleteExisting);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern bool UpdateResourceW(IntPtr h, IntPtr type, IntPtr name, ushort lang, byte[] data, uint size);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern bool UpdateResourceW(IntPtr h, IntPtr type, string name, ushort lang, byte[] data, uint size);
        [DllImport("kernel32.dll", SetLastError = true)]
        static extern bool EndUpdateResourceW(IntPtr h, bool discard);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern IntPtr LoadLibraryExW(string file, IntPtr zero, uint flags);
        [DllImport("kernel32.dll")]
        static extern bool FreeLibrary(IntPtr h);
        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern IntPtr LoadImageW(IntPtr h, string name, uint type, int w, int hgt, uint flags);
        [DllImport("user32.dll")]
        static extern bool DestroyIcon(IntPtr h);

        // Returns the number of pictures added.
        public static int Add(string exe, byte[] ico) {
            if (ico.Length < 6 || BitConverter.ToUInt16(ico, 0) != 0 || BitConverter.ToUInt16(ico, 2) != 1)
                throw new InvalidDataException("not an .ico file");
            int count = BitConverter.ToUInt16(ico, 4);
            if (count == 0 || ico.Length < 6 + 16 * count) throw new InvalidDataException("the .ico file is cut off");

            // The group: the .ico header, each entry with a resource number in place of its file offset.
            var group = new MemoryStream();
            group.Write(ico, 0, 6);
            IntPtr h = BeginUpdateResourceW(exe, false);
            if (h == IntPtr.Zero) throw new Win32Exception();
            bool done = false;
            try {
                for (int i = 0; i < count; i++) {
                    int entry = 6 + 16 * i;
                    long size = BitConverter.ToUInt32(ico, entry + 8);
                    long offset = BitConverter.ToUInt32(ico, entry + 12);
                    if (offset + size > ico.Length) throw new InvalidDataException("the .ico file is cut off");
                    var picture = new byte[size];
                    Array.Copy(ico, offset, picture, 0, size);
                    if (!UpdateResourceW(h, (IntPtr)3, (IntPtr)(FirstId + i), English, picture, (uint)size))
                        throw new Win32Exception();
                    group.Write(ico, entry, 12);
                    group.Write(BitConverter.GetBytes((ushort)(FirstId + i)), 0, 2);
                }
                byte[] g = group.ToArray();
                if (!UpdateResourceW(h, (IntPtr)14, Name, English, g, (uint)g.Length)) throw new Win32Exception();
                done = true;
            } finally {
                if (!EndUpdateResourceW(h, !done) && done) throw new Win32Exception();
            }
            return count;
        }

        // Whether Windows finds the icon under the name Godot asks for.
        public static bool Found(string exe) {
            IntPtr m = LoadLibraryExW(exe, IntPtr.Zero, 0x22); // as a data file and image resource
            if (m == IntPtr.Zero) throw new Win32Exception();
            try {
                IntPtr icon = LoadImageW(m, Name, 1, 32, 32, 0);
                if (icon == IntPtr.Zero) return false;
                DestroyIcon(icon);
                return true;
            } finally {
                FreeLibrary(m);
            }
        }
    }
}
'@
}

$count = [Cotoroid.WindowIcon]::Add($exeFull, $ico)
if (-not [Cotoroid.WindowIcon]::Found($exeFull)) {
    throw "add-window-icon: $exeFull still has no GODOT_ICON after adding it."
}
Write-Host "Window icon: $count pictures added as GODOT_ICON"
