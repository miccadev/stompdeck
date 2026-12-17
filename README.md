# Stompdeck Editor

Stompdeck Editor is a free, open-source preset librarian and editor for the DigiTech RP360 and
RP360 XP guitar multi-effects processors.

The RP360 series is discontinued, and its original editor software is not kept up to date for
current versions of Windows. Stompdeck Editor takes its place. It connects to the unit over USB,
shows the signal chain as a pedalboard, lets you edit every effect, amp and cabinet while the
unit follows in real time, and lets you store, back up, restore and share your presets as files.

![Stompdeck Editor](assets/readme/stompdeck-editor.png)

Not affiliated with DigiTech, DOD or Cor-Tek. DigiTech, RP360 and RP360 XP are trademarks of their respective owners.

**Status:** version 0.0.1, an early release. Windows only. Tested with an RP360 XP running
firmware 1.3.0 on Windows 11. The RP360 differs from the RP360 XP only in having no built-in
expression pedal. An external expression pedal or a three-button footswitch can be connected to its
control input, but only one of them at a time. The editor works the same with both models, so
testing on the RP360 XP covers both.

## Download

Download the installer from the [latest release](https://github.com/miccadev/stompdeck/releases/latest)
and run it. You need Windows 11 or newer (64-bit) and an RP360 or RP360 XP connected by USB.

> [!IMPORTANT]
> **Download Stompdeck Editor only from this repository.** The
> [Releases page](https://github.com/miccadev/stompdeck/releases) of github.com/miccadev/stompdeck is
> the only official place to download the installer. Copies offered on other websites, download
> portals or file-sharing services are not published by the developer and may have been changed.
> Stompdeck Editor is free. If anyone asks you to pay for it, it is not the official version.

### Check the download

Before you run the installer, check that its SHA-256 checksum matches the official one:

| Version | File | SHA-256 |
|---|---|---|
| 0.0.1 | `stompdeck-setup-0.0.1.exe` | `0d867041956a704ba3adac43db3fd97360f14930f8bde57932ece136d6c9aec7` |

1. Open the folder with the downloaded file in File Explorer.
2. Click the address bar, type `powershell` and press **Enter**.
3. Run:

   ```powershell
   Get-FileHash .\stompdeck-setup-0.0.1.exe -Algorithm SHA256
   ```

4. Compare the value under **Hash** with the table. Letter case does not matter, but every character
   must match.

If the checksum does not match, delete the file and do not run it.

### Windows security warnings

> [!WARNING]
> **Stompdeck Editor is not signed with a code-signing certificate, so Windows may warn you before it
> runs.** This is expected for the official installer. Check the checksum first, then continue as
> described below.

- **Your browser** may say that the file is not commonly downloaded. In Microsoft Edge, open the
  downloads list, choose **⋯** next to the file, then **Keep**, then **Show more → Keep anyway**.
  The exact wording varies between browser versions.
- **Windows SmartScreen** may show *"Windows protected your PC"*. Click **More info**, check that the
  app name is `stompdeck-setup-0.0.1.exe`, then click **Run anyway**.
- **User Account Control** asks whether to allow the installer to make changes and shows
  *Unknown publisher*. Check the file name and click **Yes**.
- **The app itself** normally starts without a warning after installation. If SmartScreen appears when
  you start Stompdeck Editor, use **More info → Run anyway** in the same way.
- **Smart App Control:** if it is turned on, Windows blocks unsigned apps and offers no
  **Run anyway** button. Windows has no way to allow a single unsigned app while Smart App Control
  is on, so Stompdeck Editor cannot be installed on that PC in that case.

## Contents

- [Download](#download)
  - [Check the download](#check-the-download)
  - [Windows security warnings](#windows-security-warnings)
- [Saying thank you](#saying-thank-you)
- [Safety](#safety)
- [Requirements](#requirements)
- [Installing](#installing)
- [Connecting the unit](#connecting-the-unit)
- [Running](#running)
- [Known unit behaviour](#known-unit-behaviour)
- [Network](#network)
- [Troubleshooting](#troubleshooting)
- [Build from source](#build-from-source)
- [Licence](#licence)
- [History](#history)

## Saying thank you

Stompdeck Editor and its source code are completely free to download, use, change and share under
the GPL-3.0-or-later licence. There are no paid versions, no extra features for supporters and no
conditions.

If you would like to leave a tip, you can do so on Ko-fi:

[![Leave a tip on Ko-fi](https://img.shields.io/badge/Ko--fi-Leave%20a%20tip-FF5E5B?logo=ko-fi&logoColor=white)](https://ko-fi.com/miccadev)

Tips are entirely voluntary and non-refundable. They help to cover maintenance and infrastructure
costs, and towards the hardware needed to build and test free versions for other operating
systems. No such version is promised, and a tip does not reserve or pay for one. A tip does not
buy anything. Every user gets the same software, the same updates and the same answers to issues,
whether they tip or not, and tips are not acknowledged publicly.

Companies that need an invoice for a contribution should write to developer@micca.dev instead of
using Ko-fi.

## Safety

- The app writes to the unit as soon as it is connected. Every edit, **Load to device**, **Store**,
  **Rename**, **Restore all**, the master level and the USB audio levels go to the unit at once.
  Store over a used slot and **Restore all** ask first, as they overwrite stored presets.
- Back up your user presets with **Backup all…** in the toolbar before you use **Restore all**.
- The app has no firmware update function and never touches the firmware.

## Requirements

- Windows 11 or newer (64-bit). The setup refuses an older Windows and installs nothing.
- A graphics driver with OpenGL 2.0 or newer. See Troubleshooting if the window does not open.
- The RP360 or RP360 XP connected with a USB data cable, for everything except editing files.

## Installing

Run `stompdeck-setup-<version>.exe` and follow its four steps.

- **Only for me** is the default. It installs to `%LOCALAPPDATA%\Programs\Stompdeck Editor` and
  needs no administrator rights. **For all users** installs to `C:\Program Files\Stompdeck Editor`,
  and Windows asks for permission when you press **Install**.
- The setup creates a Start menu shortcut, and a desktop shortcut if you tick it. The app appears
  in Windows Settings → Apps.
- **Open .rp360p and .rp360b files with Stompdeck Editor** is ticked by default. It registers both
  file types with the app's icon for the users the app is installed for. A double-clicked file opens
  in the app, or in the copy that is already running. Untick it to leave both file types alone.
  Repair keeps the earlier choice.
- **Cancel** during the install takes back everything copied or registered so far.
- Installing over an earlier version replaces the program and keeps your settings.
- If the same or a newer version is already installed, the setup offers **Repair** or
  **Uninstall**. Repair reinstalls in the same folder for the same users and keeps settings,
  presets and backups. For an install for all users, Windows asks for permission first.
- Only one setup or uninstaller runs at a time. Starting a second one brings the first to the front.
- **Check for updates when the app starts** on the last screen is saved next to the program in
  `install-defaults.json`, and it stays the app's default until you change it in Settings.

To uninstall, use Windows Settings → Apps → Stompdeck Editor → Uninstall. It removes the program
files, the shortcuts, the file types it registered and the Apps entry. A file type that belonged
to another program before goes back to it. If something cannot be removed, the last screen lists
it, so that you can delete it yourself. Your settings and log in `%LOCALAPPDATA%\Stompdeck\` are
kept unless you tick **Also remove my settings and log**. Preset files, bank files and backups you
saved are never removed, and nothing on the unit is changed. If the app is running, it is closed
first.

The program also runs without installing: `stompdeck.exe` can be started from any folder.

## Connecting the unit

The unit appears in Windows as one USB device with vendor ID 1210 and product ID 0032. It has two
parts, an audio interface and a serial port, and Stompdeck Editor uses only the serial port.

The serial port reports itself as a standard USB communications device (ACM). Windows has a
built-in driver for this class, `usbser.sys`, so the port should appear without installing
anything. This is not yet confirmed on a PC that never had DigiTech's own software installed. On
the PC it was tested on, the port uses `usbser.sys` through DigiTech's driver package. This
repository ships no drivers.

To check the connection, switch the unit on, connect it with a USB data cable and open Device
Manager → **Ports (COM & LPT)**. The unit's port is listed there with its COM number. In
PowerShell:

```
Get-PnpDevice -PresentOnly | Where-Object InstanceId -like 'USB\VID_1210&PID_0032*'
```

## Running

Start Stompdeck Editor from the Start menu, or start `stompdeck.exe`. The app looks for the unit
by its USB IDs and connects by itself, also when the unit is plugged in later. It shows the
current preset as soon as it has read it. Without a unit, **Continue offline** works with preset
files. **Connect to the unit at start** in Settings
turns the automatic connect off. To connect to a given port instead:

```
stompdeck.exe --connect COM5
```

To open a preset file at start-up, use `--open FILE` for a `.rp360p` preset or `--open FILE#N`
for preset N of a `.rp360b` backup. A file name without `--open` works as well.

Only one copy of the app runs at a time. Starting it again brings the running window to the front
and restores it if minimised. A file named on that second start opens in the running window.

The app never asks about unsaved changes. A preset of the unit that was edited but not stored
behaves as on the unit: choosing another preset leaves the edits behind. A preset opened from a
file keeps its edits in memory while the app runs, and the file changes only through **Save**
(Ctrl+S) or **Save as…**. **Export as file…** in the library writes a copy with the edits.
Closing the app drops edits that were never saved to a file.

Files and folders are chosen in the app's own file dialog. Its sidebar lists the default folder,
Desktop, Documents, Downloads, Music, every drive and the folders used last. The address bar takes
typed paths, including network paths such as `\\server\share`. Ctrl+L or F4 moves to it, and Tab
completes folder names. The dialog also has Back, Forward and Up, search, sortable columns, New
folder and F2 to rename, and it never deletes anything. **Save as…**, **Export as file…** and
**Backup all…** start in the folder that action used last, or else in the default folder for
files, `Documents\Stompdeck`. Backups go into its `Backups` folder. Each dialog keeps its size.
Settings → **Default folder for files** → **Change…** picks another folder.

Settings and the log are kept in `%LOCALAPPDATA%\Stompdeck\`: `settings.json` holds the app
settings, `stompdeck.log` the console log. The `cache` folder there keeps a copy of the user
bank and of the factory bank, so the next start lists the presets at once and reads only what
changed on the unit. The factory presets are read only once per model and firmware. To read them
again, right-click the library header and choose **Reload factory presets** or **Read all user
presets again**.

## Known unit behaviour

- **Leaving the unit's System menu after changing a setting stores the current preset.** When you
  change a setting in the System menu, such as the footswitch mode or CONTROL IN, and leave the
  menu, the unit saves its current preset into its user preset slot, unsaved changes included.
  The editor shows this as a store. The preset loses its modified mark, and the library row shows
  the stored preset. If you do not want your current changes stored, store or reload the preset
  before you change system settings.
- **The unit does not report every change.** The editor follows what the unit reports at once.
  As a safety net it also reads the unit's current preset when its window gets the focus back,
  and after 15 seconds without input and without a message from the unit, but never while the
  tuner or Preset Bypass is on. It shows any difference quietly, without marking the preset as
  modified, and notes each one in the console.

## Network

The app contacts GitHub for one thing only: the update check. It sends one HTTPS request to the
GitHub releases API for this project and reads the newest release's version, date, notes and
page address. The request carries the app's name and version, `Stompdeck-Editor/0.0.1`, and
nothing else. It sends no account, no identifiers and nothing about the unit or your presets.
Nothing is downloaded or installed. If a newer version exists, the app says so and opens the
release page in your browser when you ask it to. The check runs once at start-up. To switch it
off, clear **Check for updates at start** in Settings. **Check now** still checks when you click
it.

The installer and the uninstaller make no network access at all.

## Troubleshooting

- **Windows warns before the installer or the app runs.** The installer is not code-signed. See
  [Windows security warnings](#windows-security-warnings).
- **The unit is not found.** Check that the unit is switched on and connected with a data cable,
  not a charge-only cable, and that Device Manager lists its port under Ports (COM & LPT). The app
  keeps looking every two seconds. If the unit's port does not report the unit's USB IDs, look up
  its COM number in Device Manager and start the app with `--connect COMn`.
- **"The unit is in use by another program".** The log shows Win32 error 5, "Access is denied".
  A COM port can be open in only one program at a time. Close the other program, for example
  another editor or a serial terminal, and click **Retry**.
- **The app or the installer says "… could not open its window".** Both draw with OpenGL 2.0 or
  newer. Some virtual machines, remote desktop connections and Windows' basic display driver offer
  only OpenGL 1.1. Install the driver from the graphics card maker, or run the app on the PC itself.

If something does not work, open an issue on GitHub
(https://github.com/miccadev/stompdeck/issues) or write to developer@micca.dev.

## Build from source

### Requirements

These versions were checked on the build machine (Windows 11, x64).

| What | Version | Notes |
|---|---|---|
| Windows | 11 or newer, 64-bit (x64) | |
| Rust | 1.95 or newer, installed with rustup | Toolchain `stable-x86_64-pc-windows-msvc`. 1.95 is the minimum, because egui 0.38 needs it. Checked with 1.95.0 and 1.98.1. |
| Microsoft C++ build tools | Visual Studio 2022 Build Tools or Visual Studio 2022 | Workload **Desktop development with C++**, which includes **MSVC v143 – VS 2022 C++ x64/x86 build tools** and a **Windows 11 SDK**. Checked with MSVC 14.44 and Windows SDK 10.0.26100. |
| Git | any recent version | Checked with 2.55. |

### Steps

1. Install the Microsoft C++ build tools. Download **Build Tools for Visual Studio 2022** from
   Microsoft, run the installer and select the workload **Desktop development with C++**. Keep the
   default components, the MSVC v143 build tools and the Windows 11 SDK. If you already have Visual
   Studio 2022 with this workload, skip this step. The Rust installer in step 2 can also install
   these tools for you.
2. Install Rust. Download `rustup-init.exe` from <https://rustup.rs> and run it. Accept the
   default host `x86_64-pc-windows-msvc` and the `stable` toolchain. Open a new terminal and check
   the version:
   ```
   rustc --version
   ```
   It must show 1.95.0 or newer. To update an existing installation, run `rustup update stable`.
3. Get the source code:
   ```
   git clone https://github.com/miccadev/stompdeck.git
   cd stompdeck
   ```
4. Build the program:
   ```
   cargo build --release
   ```
   The first build downloads and compiles the dependencies and takes a few minutes. The program
   is written to `target\release\stompdeck.exe`. It is a single file with the device catalogue,
   fonts and icons built in, so you can copy it to any folder and run it from there. This build
   uses the Visual C++ runtime that came with the build tools. For a PC without that runtime, build
   the installer as described below, because its programs carry the runtime.
5. Optionally, run the tests. They need no unit:
   ```
   cargo test --workspace
   ```
   The tests use small hand-made presets in `src/stompdeck-core/tests/fixtures/`.

### Building the installer

The installer `stompdeck-setup-<version>.exe` is the `stompdeck-setup` program with the release
app, `LICENSE` and `THIRD-PARTY-NOTICES.txt` packed into it. In PowerShell, from
the repository folder:

1. Build the app and the setup program. `+crt-static` links the C runtime into both programs,
   because a fresh Windows has no Visual C++ runtime and they would not start without it. The
   other settings keep the paths of your user folder, the Rust installation and this folder out of
   the programs, where Rust would otherwise record them for error messages. They make cargo
   rebuild everything, so the build uses a folder of its own:
   ```
   $flags = @("--remap-path-prefix=$env:USERPROFILE=user", "--remap-path-prefix=$PWD=stompdeck",
              "--remap-path-prefix=$env:USERPROFILE\.rustup=rustup",
              "--remap-path-prefix=$env:USERPROFILE\.cargo=cargo", "-Clink-arg=/PDBALTPATH:%_PDB%",
              "-Ctarget-feature=+crt-static")
   $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1F
   cargo build --release --locked --target-dir target\dist-build -p stompdeck-ui -p stompdeck-setup
   Remove-Item Env:CARGO_ENCODED_RUSTFLAGS
   ```
   If `CARGO_HOME` or `RUSTUP_HOME` point somewhere else, use those folders instead.
2. Pack them:
   ```
   target\dist-build\release\stompdeck-pack.exe --stub target\dist-build\release\stompdeck-setup.exe --app target\dist-build\release\stompdeck.exe
   ```
   This writes `target\dist\stompdeck-setup-0.0.1.exe`, with the version from `Cargo.toml`.
   `--licence`, `--notices` and `--out` choose other files. The defaults are `LICENSE`,
   `THIRD-PARTY-NOTICES.txt` and that output path.
3. Note its checksum for the download page:
   ```
   Get-FileHash target\dist\stompdeck-setup-0.0.1.exe -Algorithm SHA256
   ```

A setup program that was built but not packed says so and installs nothing.

## Licence

Stompdeck Editor is free software under the GNU General Public License, version 3 or (at your
option) any later version (GPL-3.0-or-later). See [LICENSE](LICENSE). The five fonts in
[assets/fonts/](assets/fonts/) are under the SIL Open Font License 1.1, and their licence texts
are next to them. The fonts that come with egui and the third-party Rust crates, with their licences,
are listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Author: Micca Dev, <https://github.com/miccadev>

## History

On 17 December 2018 I bought a DigiTech RP360 XP. It came at the end of a long search for a
multi-effects processor, and for 169 euros it offered more than anything else I looked at.

I needed one unit for both acoustic and electric guitar, portable and good enough for rehearsals
and sessions. The RP360 XP did that job and replaced a whole pedalboard. It also answered a second
question: which effects I actually use. That showed me which real pedals I needed for a custom
pedalboard later.

Then the RP360 was discontinued, and its editor software was not kept up to date for newer
versions of Windows. When Guitar Rig Pro arrived in my setup, the unit went on the shelf for a few
years.

Now it is back in use, with a librarian and editor of its own: Stompdeck Editor, written in Rust
and running natively on Windows. I lead the project, review every change and test it on the unit.
The code is written with AI assistance. Versions for Linux and macOS may follow if there is demand.

— Micca Dev
