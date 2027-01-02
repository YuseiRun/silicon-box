<img src="assets/silicon-box.gif" alt="silicon-box demo" height="48">

# Silicon Box

A small [ratatui](https://ratatui.rs) TUI that builds and manages QEMU VMs
for running AI coding agents.

## Why does this project exist?

I was looking into using sbx docker to seal off opencode AI agents from running shell commands that read my files outside the bounds of the project. I saw you needed an account at the time I started this project. This project was created in response to that information. I hope you all enjoy and can use the project for yourselves.

## Why choose Arch btw?

It was as minimal as I needed it. This project doesn't need all the gadgets and whistles of Ubuntu or Omarchy.
Since it is making a VM that will take up space on the computer, every kb counts.
Bonus, you get to say "I run arch btw"

# Install

You must navigate to the `install-scripts` directory then run `./install-linux.sh`
The installation paths are based on where you are in the project.
This project relies on QEMU, if it is not on your machine it will be installed.

# Uninstall

You must navigate to the `install-scripts` directory then run `./uninstall-linux.sh`
The installation paths are based on where you are in the project.
This project relies on QEMU, but you will need to uninstall it yourself.

## Prerequisites

This project compiles a bundled C dependency (SQLite) at build time,
so a C toolchain must be installed before running `cargo build`.

| OS | Command |
|---|---|
| **Arch / EndeavourOS / Manjaro** | `sudo pacman -S base-devel` |
| **Debian / Ubuntu** | `sudo apt install build-essential` |
| **Fedora / RHEL** | `sudo dnf groupinstall "Development Tools"` |
| **macOS** | `xcode-select --install` |
| **Windows** | Install [MSVC Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) (select "Desktop development with C++") |


## Build and run

```
cargo build --release
./target/release/silicon-box
```

Or use the platform build scripts, which put the binary in `dist/`:

| platform | script |
|----------|--------|
| Linux    | `./build-scripts/build-linux.sh` |
| macOS    | `./build-scripts/build-macos.sh` |
| Windows  | `build-scripts/build-windows.cmd` (or `build-scripts/build-windows.ps1`) |

"Full" bundles (include QEMU so nothing must be installed):

| platform | script |
|----------|--------|
| Linux    | `./build-scripts/build-linux-full.sh` (tarball with QEMU + libraries) |
| macOS    | `./build-scripts/build-macos-full.sh` (needs `brew install qemu`) |
| Windows  | `build-scripts/build-windows-full.ps1` (needs QEMU for Windows on PATH) |

The TUI builds everywhere, but USB device discovery reads Linux sysfs
(`/sys/bus/usb/devices`), so the USB checklist is empty on macOS and
Windows.

## Requirements

Building:

- Rust toolchain (`cargo`, `rustc`)
- C toolchain (`cc`)
- SQLite is bundled and compiled
- QEMU version = 11.1.3 (other versions may work, but this has been tested on this version)

Running / creating VMs:

- QEMU: `qemu-system-x86_64` and `qemu-img`
- `bsdtar` (libarchive), `curl`, `bash`, coreutils
- OpenSSH (`ssh-keygen`) on the host to create keys for the managed key library
- KVM (`/dev/kvm`) with virtualization enabled for usable speed
- The Arch ISO (downloaded once into `~/.local/share/silicon-box/`) and roughly 15 GB free disk
- Linux for USB device discovery (reads sysfs); the TUI itself builds on macOS and Windows too

Do **not** run silicon-box as root (`sudo ./silicon-box`). It only needs root
for one thing - installing the udev rule for USB passthrough - and the TUI
asks for the sudo password when it does that. Running the whole app as root
makes the VM folders, launch scripts, `usb.rules` and the registry
(`~/.local/share/silicon-box/registry.db`) root-owned, so later runs as your
user can no longer edit or delete them; with sudo's default `HOME=/root` it
would also use `/root/.local/share/silicon-box` instead of your own registry
and ISO folder.

No Python is required.

## Start screen

- **New** - create a new VM (`vm.qcow2` in the current folder).
- **List** - VMs are tracked in a registry
  (`~/.local/share/silicon-box/registry.db`, SQLite) with their name and
  location. Missing images are shown in red and can be removed from the
  list (this never deletes the image). At the bottom you can import an
  existing `.qcow2`, or choose **Update VM rules** to harden the accounts
  and firewall of existing VMs offline (it first warns: "This could cause
  issues within already created VMs. Please confirm you want to continue.").
  Selecting a VM opens its per-VM menu: **Boot**, **Edit**, **Extract**,
  **Inject**, **Duplicate** and **Delete**. **Duplicate** checks the free
  space first, suggests an editable name such as `<name> (1)`, rejects
  invalid or taken names, and copies the disk and scripts into a new
  folder while preserving the VM's network mode and USB settings.
- **Settings** - toggle **Vim** or **Regular keyboard** mode (mouse works
  in both; vim mode shows the current mode - `NORMAL`, `INSERT`,
  `VISUAL`, `VISUAL LINE`, `VISUAL BLOCK` - in the footer), pick a theme,
  choose whether language presets default to their **min** or
  **recommended** stats (min by default), toggle whether the cache-cleanup
  question is asked, toggle the banner, edit the defaults and
  **Check for updates**: it lists
  pending pacman updates and compares the local Arch ISO with the mirror.
  `d` downloads a newer ISO as `.new` and only swaps it in once the
  download has finished (the old one becomes
  `archlinux-x86_64.iso.old-<date>`); after the next successful appliance
  boot the app asks whether to remove the old ISO - if you keep it, it is
  never used again and can be deleted by hand. **Check for app updates**
  checks GitHub for a newer silicon-box release.

### App updates

On start, silicon-box checks the latest GitHub release in the background.
If a newer version is available, the start screen asks whether to update;
`y` downloads it with a progress bar, `n` skips it. You can also run the
check from **Settings** -> **Check for app updates**.

A download is verified against the release's `.sha256` file before it is
installed in place, keeping the current install location; the updater
removes its own temporary files (the install/uninstall scripts are not
involved). On Linux and macOS the binary is replaced atomically and the
app asks to restart. Linux full bundles (the QEMU-included tarball) replace
their bundle folder and roll back if the swap fails. If the install
location needs root, silicon-box asks for your sudo password before
installing. On Windows the verified executable is staged next to the
current one and a small PowerShell helper swaps it in and restarts after
the app exits; if the folder is not writable, run silicon-box as
administrator or download the release manually. Releases without a
matching asset and checksum show a link to the GitHub release instead.

This is separate from the Arch package/ISO **Check for updates** screen:
the system/ISO updates never update the silicon-box application itself.

### Set defaults / Profiles

Defaults come in profiles: **Generic Default** (the plain defaults:
disk, RAM, tool, user, password, packages, **VM folder**, extract command,
**ISO folder**, extract destination and **SSH key** - changing a folder
moves the Arch ISO along) plus any saved profiles. Inside a profile you
edit the same values; `Reset all to app defaults` only resets that profile.
The SSH key default can be unset, `none`, a new key created inside the VM,
or an imported key from `~/.ssh` / the silicon-box key library; if a saved
key path has disappeared the screen warns you and starts at the full key
list.

- `n` creates a profile: type a name and `Tab` through what it starts
  from (Generic Default, an existing profile or Empty).
- A name that already exists asks to either **overwrite** it or save as
  the next version (`rust v2`, `rust v3`, ...).
- `d` deletes the active profile variant (Generic Default cannot be deleted).
- The first run seeds language presets for the top-10 languages (Python,
  JavaScript/TypeScript, Java, C/C++, C#, Go, Rust, PHP, Ruby, Kotlin),
  each as `(min)` and `(recommended)`; `Restore language presets` brings
  back any that were deleted. The lists show one row per language with
  **Name**, **Profile**, **Storage**, **RAM** and **Packages** columns;
  `Left`/`Right` switches the row between its `min` and `recommended`
  variant and the stats follow that choice. The **Profile stats** setting
  picks which variant each pair starts on.

Profiles only affect **new** VMs: the wizard starts by asking which one
to pre-fill from.

### Edit

- **Expand** - add space to the disk (partition/filesystem grown offline
  from the Arch ISO appliance, the VM is never booted).
- **Edit USBs** - checklist of host USB devices, pre-checked for the ones
  already passed through; unchecking removes access.
- **Edit connectivity** - All / Internet only / Intranet only / None,
  applied to the launch script and the guest firewall offline.
- **Edit memory** - change the RAM.
- **Edit nickname** - rename the VM in the lists.
- **Connect a launch script** - use an existing boot script.
- **Edit extract command** - change how files are copied out.
- **Edit SSH key** - always available: create a new key inside the VM or
  import a host key from `~/.ssh` (or one created with `n` into the
  silicon-box key library). The key is written offline through the Arch ISO
  appliance, with `~/.ssh` mode 700, private key 600, public key 644 and
  correct ownership; non-standard key names also get an `IdentityFile` line
  in `~/.ssh/config`. Imported private keys are embedded in the generated
  script, so that script is written with mode 700.

### Duplicate

**Duplicate** copies a VM from its per-VM menu. It checks host free space
with the same rules as the New VM wizard (refusing a copy larger than the
free space and asking for confirmation above half), then prompts for an
editable name defaulting to `<current name> (1)` (incrementing to the first
free suffix). Names are rejected if empty, containing `/`, already used by
another VM, or matching an existing folder. The disk is copied bit-for-bit
(so the guest firewall rules stay intact), and the launch script,
`vm.conf`, USB rules and USB helper are regenerated for the new name and
disk using the source VM's network mode, memory and USB devices; custom
launch scripts and other files are copied with references to the new disk
and name.

### Update VM rules

The **Update VM rules** entry at the bottom of the **List** screen applies
the latest account and firewall hardening to every existing VM without
booting it: it uses the same Arch ISO appliance as the other offline
operations. It shows the warning "This could cause issues within already
created VMs. Please confirm you want to continue." and only starts after
you confirm with `y`. Inside each VM it removes the old generated
passwordless-sudo drop-in (`/etc/sudoers.d/10-*`), removes accounts from
the `wheel` group, lifts the immutability on `/etc/nftables.conf`, sets it
back to root-owned mode `600` and makes it immutable again.

### Extract

Copies a file or folder out of the VM image: the disk is mounted
read-only in the Arch ISO appliance and the destination folder is shared
in via 9p, so only the extracted data needs free space (no image copy,
not 2x). Size is checked before copying. If it cannot extract, it tells
you to ask AI to do it at that path.

## New VM wizard

1. **Profile** - Generic Default or a saved profile; the wizard is
   pre-filled from it (the last used language row is pre-selected).
   Preset rows start on the **Profile stats** variant and `Left`/`Right`
   switches between `min` and `recommended` before `Enter`.
2. **Disk size** (GiB, at least 6) - the suggested size is capped at half
   of the free space (keeping 1 GiB for the host); going above that asks
   first, a size larger than the free space is refused, and with less than
   10 GiB left it suggests freeing up space on the host
3. **RAM** (GiB, 1-128) - a suggested value never goes above half of this
   computer's RAM; above half it shows the profile's minimum and asks
   before continuing, and a VM can never take all of the host's RAM
4. **Network access**: All / Internet only / Intranet only / None
5. **USB passthrough**: y/n, then a checklist of the host USB devices
6. **Account**: username, password, root password, auto login
   (passwords are masked; the eye toggle reveals them - click it or press
   Space in normal mode)
7. **Git** - whether to use git in the VM; if yes, whether to import your
   global git config (`~/.gitconfig`) into the VM, then whether to install
   `openssh` for pulling and pushing over SSH. A config that cannot be read
   is only a warning, not a failure: use **Inject** to add it later
8. **SSH key** - offered only when you answered yes to `openssh`: choose
   none, create a new ed25519 key inside the VM, import a key from
   `~/.ssh`, or press `n` to create a library key with the host's
   `ssh-keygen`. Back returns to the openssh question
9. **GUI application?** - if yes, `weston` + `mesa` are installed;
   Weston Headless (`weston --backend=headless-backend.so`) is the
   recommended way to test GUI apps headlessly and take screenshots
10. **Editor** - vi, vim, neovim or none
11. **AI coding tool** - pick the coding agent (or add a package)
12. **Extra packages** - comma separated; they are resolved inside the VM
    (pacman first, then the AUR) and a broken one is skipped
13. **Cache cleanup** - remove the unused yay/pacman cache inside the VM
    to free space (recommended yes); `d` always cleans and stops asking,
    and Settings can turn the question back on
14. **Launch script name** - defaults to `run-{SIZE}GB-{A|I|L|N}.sh`
    (A=All, I=Internet only, L=LAN only, N=None); existing files get a
    `-1`, `-2`, ... suffix
15. **Nickname** - optional friendly name for the VM list
16. **Confirm** - then the TUI runs the install and streams the progress

Navigation is vim-flavoured: `j`/`k` move, `h`/Esc go back, `g`/`G` jump.
On the account screen `Esc` switches between INSERT and NORMAL mode,
`i` edits, `Ctrl-W`/`Ctrl-U` delete a word/line.

## Output

`run-vm.sh` boots the VM (serial console, login as the configured user).
`install-vm.sh` is the unattended installer: it creates the disk,
downloads the Arch ISO if needed, boots the live environment and installs
Arch + Ai Coding Agents over the serial console.

The guest gets an AI coding agent, `base-devel`, the language packages of the chosen
profile (the Rust profiles add `rustup` and set up its stable toolchain),
USB tooling (`usbutils`, `libusb`) when USB devices are selected, and
wireless tooling (`iwd`, `linux-firmware`, `wireless-regdb`) when network
access is enabled.

The VM account has **no sudo privileges**: it is not added to the `wheel`
group, no passwordless-sudo file is written, and only `root` can
administer the VM. `/etc/nftables.conf` is root-owned with mode `600` and
marked immutable with `chattr +i`; **Edit connectivity** lifts the
immutability before rewriting the firewall rules offline and restores the
ownership, mode and immutable flag afterwards. Firewall rules follow the
network mode:

| mode           | egress policy                     |
|----------------|-----------------------------------|
| All            | unrestricted                      |
| Internet only  | private/LAN destinations dropped  |
| Intranet only  | only private destinations allowed |
| None           | no network device at all          |

See **Requirements** below.

## CI and releases

Workflow files are included for GitHub Actions (`.github/workflows/`),
Forgejo Actions (`.forgejo/workflows/`) and GitLab CI (`.gitlab-ci.yml`).

Every pull request into `main` runs:

- `cargo test --all-targets`
- coverage with `cargo llvm-cov`, which fails below **85% line coverage**
- a release build

Require those checks in branch protection for `main` so a merge cannot happen
while they fail (GitHub and Forgejo: protected branch with required status
checks; GitLab: "Pipelines must succeed" merge check).

A merge to `main` reads the version from `Cargo.toml`, creates the
`v<version>` tag and release (skipped if the tag already exists) and attaches:

- the standard Linux binary from `build-scripts/build-linux.sh`
- the bundled Linux tarball from `build-scripts/build-linux-full.sh` (QEMU included)

The macOS and Windows standard and bundled builds are commented out in the
GitHub workflows (CI and release) until runners for them are available;
the GitLab and Forgejo configs also keep macOS/Windows jobs commented out.
Bump the version in `Cargo.toml` to cut the next release. The GitHub
workflow builds the standard release on Linux; the build scripts for macOS
and Windows remain in `build-scripts/` and can be re-enabled by uncommenting
the matrix entries.

## Support

I'd really appreciate just a star on the repo, but if you want to contribute monetarily to the project, you can buy me a coffee: [![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-support-yellow?logo=buymeacoffee)](https://buymeacoffee.com/YuseiRun)
