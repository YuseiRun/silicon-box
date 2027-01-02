use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    app::{DEFAULT_EXTRACT_COMMAND, Editor, NetMode},
    packages::{PackageCheck, Source},
    usb::UsbDevice,
};

pub const VM_NAME: &str = "opencode-vm";
pub const HOSTNAME: &str = "silicon-box";
pub const DISK: &str = "vm.qcow2";
pub const ISO_NAME: &str = "archlinux-x86_64.iso";
pub const ISO_URL: &str = "https://geo.mirror.pkgbuild.com/iso/latest/archlinux-x86_64.iso";
pub const MIRROR_ISO_LISTING: &str = "https://geo.mirror.pkgbuild.com/iso/latest/";
/// udev rules for the VM's USB devices, kept in the VM folder.
pub const USB_RULES: &str = "usb.rules";
/// Helper that links `usb.rules` into /etc/udev/rules.d (run with sudo).
pub const USB_HELPER: &str = "install-usb-rules.sh";
/// Drop-in with the per-VM sudo command allowlist.
pub const SUDOERS_DEST: &str = "/etc/sudoers.d/20-silicon-box";
/// Default allowed sudo commands for a new or older VM.
pub const DEFAULT_SUDO_INPUT: &str = "poweroff, shutdown";

const RUN_TEMPLATE: &str = include_str!("../templates/run-vm.sh");
const INSTALL_TEMPLATE: &str = include_str!("../templates/install-vm.sh");
const GUEST_TEMPLATE: &str = include_str!("../templates/guest-setup.sh");
const TARGET_TEMPLATE: &str = include_str!("../templates/target-setup.sh");
const EXPAND_TEMPLATE: &str = include_str!("../templates/expand-vm.sh");
const EXPAND_GUEST_TEMPLATE: &str = include_str!("../templates/expand-guest.sh");
const EDIT_NET_TEMPLATE: &str = include_str!("../templates/edit-net-vm.sh");
const EDIT_NET_GUEST_TEMPLATE: &str = include_str!("../templates/edit-net-guest.sh");
const UPDATE_RULES_TEMPLATE: &str = include_str!("../templates/update-rules-vm.sh");
const UPDATE_RULES_GUEST_TEMPLATE: &str = include_str!("../templates/update-rules-guest.sh");
const EDIT_SUDO_TEMPLATE: &str = include_str!("../templates/edit-sudo-vm.sh");
const EDIT_SUDO_GUEST_TEMPLATE: &str = include_str!("../templates/edit-sudo-guest.sh");
const EDIT_SSH_TEMPLATE: &str = include_str!("../templates/edit-ssh-vm.sh");
const EDIT_SSH_GUEST_TEMPLATE: &str = include_str!("../templates/edit-ssh-guest.sh");
const EXTRACT_TEMPLATE: &str = include_str!("../templates/extract-vm.sh");
const EXTRACT_GUEST_TEMPLATE: &str = include_str!("../templates/extract-guest.sh");
const INJECT_TEMPLATE: &str = include_str!("../templates/inject-vm.sh");
const INJECT_GUEST_TEMPLATE: &str = include_str!("../templates/inject-guest.sh");
const DRIVER_TEMPLATE: &str = include_str!("../templates/drive.sh");
const UPDATE_ISO_TEMPLATE: &str = include_str!("../templates/update-iso.sh");

const INTERNET_ONLY_RULES: &str = r##"#!/usr/sbin/nft -f
# Internet-only egress: drop all private/LAN destinations, keep WAN
# and the QEMU/SLIRP DNS proxy at 10.0.2.3.
flush ruleset

table inet filter {
    chain input {
        type filter hook input priority filter; policy drop;
        iifname "lo" accept
        ct state established,related accept
        udp sport 67 accept
        icmp type echo-request accept
    }

    chain output {
        type filter hook output priority filter; policy accept;
        oifname "lo" accept
        udp dport 67 accept
        ip daddr 10.0.2.3 udp dport 53 accept
        ip daddr 10.0.2.3 tcp dport 53 accept
        ip daddr { 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16 } drop
        ip6 daddr { ::1, fc00::/7, fe80::/10 } drop
    }
}"##;

const LAN_ONLY_RULES: &str = r##"#!/usr/sbin/nft -f
# LAN-only egress: allow private destinations, drop the internet.
flush ruleset

table inet filter {
    chain input {
        type filter hook input priority filter; policy drop;
        iifname "lo" accept
        ct state established,related accept
        udp sport 67 accept
        icmp type echo-request accept
    }

    chain output {
        type filter hook output priority filter; policy accept;
        oifname "lo" accept
        udp dport 67 accept
        ip daddr 10.0.2.3 udp dport 53 accept
        ip daddr 10.0.2.3 tcp dport 53 accept
        ip daddr != { 10.0.0.0/8, 100.64.0.0/10, 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16 } drop
        ip6 daddr != { ::1, fc00::/7, fe80::/10 } drop
    }
}"##;

/// SSH key setup embedded into a generated script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshKeySetup {
    None,
    /// Create a fresh ed25519 key inside the VM.
    Create,
    /// Copy an existing key pair into the VM.
    Import {
        name: String,
        private: String,
        public: Option<String>,
    },
}

impl SshKeySetup {
    pub fn from_material(material: crate::host::SshKeyMaterial) -> Self {
        SshKeySetup::Import {
            name: material.name,
            private: material.private,
            public: material.public,
        }
    }
}

pub struct Options {
    pub disk_gib: u64,
    pub memory_gib: u64,
    pub net: NetMode,
    pub username: String,
    pub password: String,
    pub root_password: String,
    pub autologin: bool,
    pub packages: Vec<PackageCheck>,
    pub script_name: String,
    pub gui: bool,
    pub editor: Editor,
    pub tool: Option<PackageCheck>,
    /// file name of the VM disk (new VMs use their nickname)
    pub disk_name: String,
    /// where the Arch ISO is kept (templates look there first)
    pub iso_dir: PathBuf,
    /// git was requested for the VM
    pub git: bool,
    /// the host's global git config, copied into the VM user's home
    pub git_config: Option<String>,
    /// openssh was requested for pulling/pushing over SSH
    pub git_ssh: bool,
    /// SSH key copied into or created in the VM
    pub ssh_key: SshKeySetup,
    /// clean the unused yay/pacman cache at the end of the install
    pub clean_cache: bool,
    /// canonical commands the VM user may run with sudo
    pub sudo_commands: Vec<String>,
}

pub fn generate(options: &Options, usbs: &[&UsbDevice], out: &Path) -> io::Result<Vec<PathBuf>> {
    // ---- run-vm.sh -------------------------------------------------------
    // written by write_run_script() below, together with vm.conf

    // ---- install-vm.sh ---------------------------------------------------
    let mut extra_packages = String::new();
    if !usbs.is_empty() {
        extra_packages.push_str(" usbutils libusb");
    }
    if options.net.needs_network() {
        // wireless tooling: iwd is enabled in the target setup
        extra_packages.push_str(" iwd wireless-regdb linux-firmware");
    }
    if options.gui {
        // headless GUI testing: weston's headless backend + software GL
        extra_packages.push_str(" weston mesa");
    }

    let autologin_setup = if options.autologin {
        format!(
            r#"echo '### [target] serial console autologin'
mkdir -p /etc/systemd/system/serial-getty@ttyS0.service.d
cat > /etc/systemd/system/serial-getty@ttyS0.service.d/autologin.conf <<'EOF'
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin {username} --noclear %I xterm-256color
EOF
"#,
            username = options.username
        )
    } else {
        "echo '### [target] serial console: manual login'\n".to_string()
    };

    let tool_setup = match &options.tool {
        Some(tool) if tool.name == "opencode" => format!(
            r#"echo '### [target] opencode'
sudo -u {user} -H bash -lc 'curl -fsSL https://opencode.ai/install | bash'
grep -q '.opencode/bin' /home/{user}/.bashrc || echo 'export PATH="$HOME/.opencode/bin:$PATH"' >> /home/{user}/.bashrc
sudo -u {user} -H /home/{user}/.opencode/bin/opencode --version
"#,
            user = options.username
        ),
        Some(tool) => format!(
            "echo '### [target] tool: {} (installed as package {})'\n",
            tool.name, tool.name
        ),
        None => String::new(),
    };

    // the selected tool is installed as a package unless it is opencode
    let mut packages_to_install = options.packages.clone();
    if let Some(tool) = &options.tool {
        if tool.name != "opencode" {
            packages_to_install.push(tool.clone());
        }
    }
    if options.git_ssh && !packages_to_install.iter().any(|p| p.name == "openssh") {
        packages_to_install.push(PackageCheck {
            name: "openssh".into(),
            source: Source::Official,
        });
    }

    let target = TARGET_TEMPLATE
        .replace("@HOSTNAME@", HOSTNAME)
        .replace("@USERNAME@", &options.username)
        .replace("@PASSWORD_Q@", &shell_quote(&options.password))
        .replace("@ROOT_PASSWORD_Q@", &shell_quote(&options.root_password))
        .replace("@AUTOLOGIN_SETUP@", &autologin_setup)
        .replace("@TOOL_SETUP@", &tool_setup)
        .replace("@NETWORK_SETUP@", &network_setup(options.net))
        .replace("@WIRELESS_SETUP@", &wireless_setup(options.net))
        .replace("@NFTABLES_SETUP@", &nftables_setup(options.net))
        .replace(
            "@PACKAGE_SETUP@",
            &package_setup(&packages_to_install, &options.username),
        )
        .replace("@GIT_SETUP@", &git_setup(options))
        .replace("@CACHE_CLEANUP@", &cache_cleanup(options))
        .replace(
            "@SUDO_SETUP@",
            &sudo_setup(&options.username, &options.sudo_commands),
        )
        // insert user key material last so placeholders inside it survive
        .replace("@SSH_SETUP@", &ssh_target_setup(options));

    let resolv_fix = if options.net.needs_network() {
        "rm -f \"$MNT/etc/resolv.conf\"\nln -s /run/systemd/resolve/stub-resolv.conf \"$MNT/etc/resolv.conf\"\n"
    } else {
        ""
    };

    let editor_package = match options.editor.package() {
        Some(package) => format!(" {package}"),
        None => String::new(),
    };

    let guest = GUEST_TEMPLATE
        .replace("@EDITOR_PACKAGE@", &editor_package)
        .replace("@EXTRA_PACKAGES@", &extra_packages)
        .replace("@RESOLV_FIX@", resolv_fix)
        .replace("@TARGET_SETUP@", &target);

    // the QEMU name follows the disk: NICKNAME.qcow2 -> NICKNAME
    let vm_name = disk_stem(&options.disk_name);
    let install = INSTALL_TEMPLATE
        .replace("@VM_NAME@", vm_name)
        .replace("@DISK@", &options.disk_name)
        .replace("@DISK_SIZE@", &format!("{}G", options.disk_gib))
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(&options.iso_dir))
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end())
        .replace("@GUEST_SETUP@", &guest);

    // ---- write -----------------------------------------------------------
    let mut written = Vec::new();
    written.push(write_run_script(
        out,
        &options.script_name,
        options.net,
        usbs,
        &options.disk_name,
        options.memory_gib,
    )?);
    update_vm_conf(
        out,
        &[
            ("user", options.username.as_str()),
            ("sudo", &options.sudo_commands.join(", ")),
        ],
    )?;
    if !usbs.is_empty() {
        // the rule and its helper stay when the scripts are deleted, so an
        // installed udev symlink never dangles
        write_usb_rules(out, disk_stem(&options.disk_name), usbs)?;
    }
    let path = out.join("install-vm.sh");
    fs::write(&path, install)?;
    set_script_mode(&path, matches!(options.ssh_key, SshKeySetup::Import { .. }))?;
    written.push(path);
    Ok(written)
}

/// QEMU name for a disk file: `my-vm.qcow2` -> `my-vm`.
fn disk_stem(disk: &str) -> &str {
    disk.strip_suffix(".qcow2").unwrap_or(disk)
}

fn run_qemu_lines(net: NetMode, usbs: &[&UsbDevice], disk: &str, memory_gib: u64) -> Vec<String> {
    let mut lines = vec![
        format!("-name {}", disk_stem(disk)),
        "-enable-kvm".to_string(),
        "-cpu host".to_string(),
        format!("-m {memory_gib}G"),
        "-smp 4".to_string(),
        format!("-drive file={disk},format=qcow2,if=virtio"),
    ];
    if net.needs_network() {
        lines.push("-netdev user,id=net0,ipv6=off".into());
        lines.push("-device virtio-net-pci,netdev=net0".into());
    }
    if !usbs.is_empty() {
        lines.push("-device qemu-xhci,id=xhci".into());
        for usb in usbs {
            lines.push(format!(
                "-device usb-host,vendorid=0x{},productid=0x{}",
                usb.vendor, usb.product
            ));
        }
    }
    lines.push("-nographic".into());
    lines
}

pub fn build_run_script(net: NetMode, usbs: &[&UsbDevice], disk: &str, memory_gib: u64) -> String {
    RUN_TEMPLATE.replace("@VM_NAME@", disk_stem(disk)).replace(
        "@QEMU_ARGS@",
        &run_qemu_lines(net, usbs, disk, memory_gib).join(" \\\n  "),
    )
}

/// Write a launch script (and `vm.conf`, which remembers the settings).
pub fn write_run_script(
    dir: &Path,
    script_name: &str,
    net: NetMode,
    usbs: &[&UsbDevice],
    disk: &str,
    memory_gib: u64,
) -> io::Result<PathBuf> {
    let path = dir.join(script_name);
    fs::write(&path, build_run_script(net, usbs, disk, memory_gib))?;
    make_executable(&path)?;
    update_vm_conf(
        dir,
        &[
            ("disk", disk),
            ("net", net.key()),
            ("mem", &memory_gib.to_string()),
            ("script", script_name),
        ],
    )?;
    Ok(path)
}

/// Read the `key=value` lines of a VM's `vm.conf`, preserving their order.
fn vm_conf_entries(dir: &Path) -> Vec<(String, String)> {
    let Ok(text) = fs::read_to_string(dir.join("vm.conf")) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

/// Update or add keys in `vm.conf` without dropping metadata such as
/// `user=` and `sudo=`.
pub fn update_vm_conf(dir: &Path, updates: &[(&str, &str)]) -> io::Result<()> {
    let mut entries = vm_conf_entries(dir);
    for (key, value) in updates {
        if let Some((_, existing)) = entries.iter_mut().find(|(name, _)| name == key) {
            *existing = (*value).to_string();
        } else {
            entries.push(((*key).to_string(), (*value).to_string()));
        }
    }
    let mut text = String::new();
    for (key, value) in entries {
        text.push_str(&format!("{key}={value}\n"));
    }
    fs::write(dir.join("vm.conf"), text)
}

/// Persist the VM user and its normalized sudo command list in `vm.conf`.
pub fn set_vm_sudo_settings(
    dir: &Path,
    username: &str,
    commands: &[String],
) -> io::Result<()> {
    update_vm_conf(
        dir,
        &[("user", username), ("sudo", &commands.join(", "))],
    )
}

/// Name of the udev rule linked into /etc/udev/rules.d for a VM, e.g.
/// `99-silicon-box-drobo.rules`. The `99-` prefix only makes it run last.
pub fn usb_rule_link_name(nickname: &str) -> String {
    format!(
        "99-silicon-box-{}.rules",
        crate::app::sanitize_stem(nickname)
    )
}

/// Where the VM's udev rule is linked to, e.g.
/// `/etc/udev/rules.d/99-silicon-box-drobo.rules`.
pub fn usb_rule_dest(nickname: &str) -> PathBuf {
    Path::new("/etc/udev/rules.d").join(usb_rule_link_name(nickname))
}

/// udev rules that let QEMU open the VM's USB devices, one line per device.
/// Without them usb-host cannot claim the device and the guest never sees it.
pub fn usb_rules_content(nickname: &str, usbs: &[&UsbDevice]) -> String {
    let mut out = format!(
        "# silicon-box: USB passthrough for VM \"{nickname}\"\n\
         # Lets QEMU open these devices. While the VM runs, the host cannot use them.\n"
    );
    let mut seen: Vec<(String, String)> = Vec::new();
    for usb in usbs {
        let vendor = usb.vendor.trim().to_ascii_lowercase();
        let product = usb.product.trim().to_ascii_lowercase();
        if vendor.is_empty()
            || product.is_empty()
            || seen.contains(&(vendor.clone(), product.clone()))
        {
            continue;
        }
        seen.push((vendor.clone(), product.clone()));
        out.push_str(&format!(
            "SUBSYSTEM==\"usb\", ATTR{{idVendor}}==\"{vendor}\", ATTR{{idProduct}}==\"{product}\", MODE=\"0666\"\n"
        ));
    }
    out
}

/// `install-usb-rules.sh`: links `usb.rules` into /etc/udev/rules.d and
/// reloads udev. Needs root, so the app writes it instead of running it.
pub fn usb_helper_script(nickname: &str) -> String {
    let dest = usb_rule_dest(nickname).display().to_string();
    format!(
        r#"#!/bin/bash
# Grant QEMU access to this VM's USB devices (generated by silicon-box).
#
#   sudo ./install-usb-rules.sh            install or update the udev rule
#   sudo ./install-usb-rules.sh --remove   remove it again
#
# The rule only changes permissions on the USB devices. While the VM is
# running, the host cannot use them - unmount them on the host first.
set -euo pipefail

DEST="{dest}"

if [ "$(id -u)" -ne 0 ]; then
    echo "This needs root to write $DEST and reload udev." >&2
    echo "Run it with: sudo \"$0\"" >&2
    exit 1
fi

DIR="$(cd "$(dirname "$0")" && pwd)"
SOURCE="$DIR/usb.rules"

if [ "${{1:-}}" = "--remove" ]; then
    rm -f "$DEST"
    echo "Removed $DEST"
else
    if [ ! -f "$SOURCE" ]; then
        echo "Missing $SOURCE - regenerate the USB settings in silicon-box." >&2
        exit 1
    fi
    ln -sfn "$SOURCE" "$DEST"
    echo "Linked $DEST -> $SOURCE"
fi

udevadm control --reload-rules
udevadm trigger --subsystem-match=usb
echo "udev rules reloaded."
if [ "${{1:-}}" != "--remove" ]; then
    echo "While the VM is running, the host cannot use the passed-through USB devices."
fi
"#
    )
}

/// Write `usb.rules` and `install-usb-rules.sh` into the VM folder.
/// With no devices the rule file keeps only comments, so an installed
/// symlink stays valid but inert.
pub fn write_usb_rules(
    dir: &Path,
    nickname: &str,
    usbs: &[&UsbDevice],
) -> io::Result<Vec<PathBuf>> {
    let rules = dir.join(USB_RULES);
    fs::write(&rules, usb_rules_content(nickname, usbs))?;
    let helper = dir.join(USB_HELPER);
    fs::write(&helper, usb_helper_script(nickname))?;
    make_executable(&helper)?;
    Ok(vec![rules, helper])
}

#[derive(Default)]
pub struct RunConfig {
    pub usbs: Vec<(String, String)>,
    pub net: Option<NetMode>,
    pub memory_gib: Option<u64>,
    /// launch script name, only when it was generated by silicon-box
    pub script: Option<String>,
    /// VM user stored in `vm.conf`
    pub username: Option<String>,
    /// allowed sudo commands stored in `vm.conf` (`None` = not recorded)
    pub sudo_commands: Option<Vec<String>>,
}

/// Default launch script name: run-{SIZE}GB-{A|I|L|N}.sh
pub fn default_script_name(size_gib: u64, net: NetMode) -> String {
    format!("run-{size_gib}GB-{}.sh", net.letter())
}

/// Ensure a launch script name ends in `.sh`.
pub fn with_script_extension(name: &str) -> String {
    if name.ends_with(".sh") {
        name.to_string()
    } else {
        format!("{name}.sh")
    }
}

/// Append -1, -2, ... until the name is free in `dir`.
pub fn unique_script_name(dir: &Path, base: &str) -> String {
    if !dir.join(base).exists() {
        return base.to_string();
    }
    let stem = base.strip_suffix(".sh").unwrap_or(base);
    let mut n = 1;
    loop {
        let candidate = format!("{stem}-{n}.sh");
        if !dir.join(&candidate).exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Read the VM's current USB/network settings back from `vm.conf` and/or
/// its launch script (`run-vm.sh`, `run-*.sh`, or another qemu script).
pub fn read_run_config(dir: &Path) -> RunConfig {
    let mut net = None;
    let mut memory_gib = None;
    let mut saved_script = None;
    let mut from_conf = false;
    let mut username = None;
    let mut sudo_commands = None;
    for (key, value) in vm_conf_entries(dir) {
        match key.as_str() {
            "net" => net = NetMode::from_key(&value),
            "mem" => memory_gib = value.parse().ok(),
            "script" => {
                saved_script = Some(value);
                from_conf = true;
            }
            "user" if !value.is_empty() => username = Some(value),
            "sudo" => {
                if let Ok(commands) = sudo_commands_from_input(&value) {
                    sudo_commands = Some(commands);
                }
            }
            _ => {}
        }
    }

    let mut source = saved_script
        .as_deref()
        .map(|name| dir.join(name))
        .filter(|path| path.is_file());
    if source.is_none() && dir.join("run-vm.sh").is_file() {
        source = Some(dir.join("run-vm.sh"));
    }
    if source.is_none() {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut candidates: Vec<PathBuf> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "sh"))
                .filter(|path| {
                    !matches!(
                        path.file_name().and_then(|name| name.to_str()),
                        Some(
                            "install-vm.sh"
                                | "expand-vm.sh"
                                | "edit-net-vm.sh"
                                | "edit-ssh-vm.sh"
                                | "edit-sudo-vm.sh"
                                | "update-rules-vm.sh"
                                | "extract-vm.sh"
                        )
                    )
                })
                .collect();
            // prefer our generated run-*.sh scripts over anything else
            candidates.sort_by_key(|path| {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("")
                    .to_string();
                (!name.starts_with("run-"), name)
            });
            // a boot script runs qemu without an ISO (-cdrom); the
            // appliance scripts all boot the ISO
            source = candidates.into_iter().find(|path| {
                active_text(path)
                    .map(|text| text.contains("qemu-system-x86_64") && !text.contains("-cdrom"))
                    .unwrap_or(false)
            });
        }
    }

    let mut usbs = Vec::new();
    let mut script = None;
    if let Some(path) = source {
        if let Ok(text) = fs::read_to_string(&path) {
            usbs = text.lines().filter_map(parse_usb_line).collect();
            let active = active_text(&path).unwrap_or_default();
            if net.is_none() {
                net = Some(if active.contains("-netdev user") {
                    NetMode::InternetOnly
                } else {
                    NetMode::None
                });
            }
            if from_conf || text.contains("generated by silicon-box") {
                script = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string());
            }
        }
    }
    RunConfig {
        usbs,
        net,
        memory_gib,
        script,
        username,
        sudo_commands,
    }
}

/// Boot scripts in `dir` (qemu without an ISO), run-*.sh first.
pub fn boot_scripts(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "sh"))
        .filter(|path| {
            active_text(path)
                .map(|text| text.contains("qemu-system-x86_64") && !text.contains("-cdrom"))
                .unwrap_or(false)
        })
        .filter_map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().to_string())
        })
        .collect();
    found.sort_by_key(|name| (!name.starts_with("run-"), name.clone()));
    found
}

/// Point the VM's `vm.conf` at an existing launch script.
pub fn set_run_script(dir: &Path, script: &str) -> io::Result<()> {
    let config = read_run_config(dir);
    let disk = vm_conf_entries(dir)
        .into_iter()
        .find_map(|(key, value)| (key == "disk").then_some(value))
        .unwrap_or_default();
    update_vm_conf(
        dir,
        &[
            ("disk", &disk),
            ("net", config.net.unwrap_or(NetMode::InternetOnly).key()),
            ("mem", &config.memory_gib.unwrap_or(4).to_string()),
            ("script", script),
        ],
    )
}

/// Script text without comment lines, so a comment mentioning `-cdrom`
/// cannot make a boot script look like an ISO appliance.
fn active_text(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn parse_usb_line(line: &str) -> Option<(String, String)> {
    let rest = line.split("usb-host,").nth(1)?;
    let mut vendor = None;
    let mut product = None;
    for part in rest.split(',') {
        let part = part.trim();
        if let Some(value) = part.strip_prefix("vendorid=0x") {
            vendor = Some(hex_id(value));
        }
        if let Some(value) = part.strip_prefix("productid=0x") {
            product = Some(hex_id(value));
        }
    }
    Some((vendor?, product?))
}

fn hex_id(value: &str) -> String {
    value
        .chars()
        .take_while(|c| c.is_ascii_hexdigit())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Generate `edit-net-vm.sh`: rewrites the guest firewall offline.
pub fn generate_edit_net(
    disk: &str,
    net: NetMode,
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    let rules = match net {
        NetMode::InternetAndLan => "flush ruleset",
        NetMode::InternetOnly | NetMode::None => INTERNET_ONLY_RULES.trim_end(),
        NetMode::LanOnly => LAN_ONLY_RULES.trim_end(),
    };
    let enable = if net == NetMode::InternetAndLan {
        "0"
    } else {
        "1"
    };

    let guest = EDIT_NET_GUEST_TEMPLATE
        .replace("@NFT_RULES@", rules)
        .replace("@ENABLE_NFT@", enable);

    let script = EDIT_NET_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@DISK@", disk)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@GUEST_EDIT_NET@", &guest)
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end());

    let path = out.join("edit-net-vm.sh");
    fs::write(&path, script)?;
    make_executable(&path)?;
    Ok(path)
}

/// Generate `update-rules-vm.sh`: hardens the accounts and firewall of
/// existing VMs offline.
pub fn generate_update_rules(disks: &[PathBuf], iso_dir: &Path, out: &Path) -> io::Result<PathBuf> {
    if disks.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no VM disks to update",
        ));
    }
    let list = disks
        .iter()
        .map(|disk| shell_quote(&disk.display().to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    let script = UPDATE_RULES_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@DISKS@", &list)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace(
            "@GUEST_UPDATE_RULES@",
            UPDATE_RULES_GUEST_TEMPLATE.trim_end(),
        )
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end());

    let path = out.join("update-rules-vm.sh");
    fs::write(&path, script)?;
    make_executable(&path)?;
    Ok(path)
}

/// Whether a VM account name is safe for shell scripts and sudoers.
pub fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name != "root"
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn valid_sudo_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 200
        && token
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '+' | '-' | '@'))
}

fn canonical_sudo_command(entry: &str) -> Result<String, String> {
    if entry.chars().any(char::is_control) {
        return Err("control characters are not allowed".into());
    }
    let tokens: Vec<&str> = entry.split_whitespace().collect();
    if tokens.is_empty() {
        return Err("command is empty".into());
    }
    if tokens.iter().any(|token| !valid_sudo_token(token)) {
        return Err("only command names, absolute paths and simple arguments are allowed".into());
    }
    let first = tokens[0];
    let program = if first.starts_with('/') {
        let parts: Vec<&str> = first.split('/').skip(1).collect();
        if parts.is_empty()
            || parts.iter().any(|part| part.is_empty() || *part == "." || *part == "..")
        {
            return Err("invalid absolute command path".into());
        }
        first.to_string()
    } else {
        if first.contains('/') {
            return Err("command paths must start with /".into());
        }
        format!("/usr/bin/{first}")
    };
    let mut parts = vec![program];
    parts.extend(tokens[1..].iter().map(|token| (*token).to_string()));
    Ok(parts.join(" "))
}

/// Parse comma-separated commands into canonical sudoers command specs.
/// Bare names are expanded to `/usr/bin/<name>`.
pub fn sudo_commands_from_input(input: &str) -> Result<Vec<String>, String> {
    let mut commands: Vec<String> = Vec::new();
    for entry in input
        .split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
    {
        let command = canonical_sudo_command(entry)
            .map_err(|reason| format!("Invalid sudo command '{entry}': {reason}."))?;
        if !commands.contains(&command) {
            if commands.len() >= 64 {
                return Err("Too many sudo commands (limit 64).".into());
            }
            commands.push(command);
        }
    }
    Ok(commands)
}

/// Human-readable canonical command list for `vm.conf` and screens.
pub fn format_sudo_commands(commands: &[String]) -> String {
    commands.join(", ")
}

/// Contents of `/etc/sudoers.d/20-silicon-box`. An empty list still gets a
/// comment-only file so updates can distinguish it from an older VM.
pub fn sudoers_content(username: &str, commands: &[String]) -> String {
    let mut text = format!(
        "# Generated by silicon-box - allowed sudo commands for {username}\n"
    );
    if !commands.is_empty() {
        text.push_str(&format!(
            "{username} ALL=(root) {}\n",
            commands.join(", ")
        ));
    }
    text
}

fn sudo_setup(username: &str, commands: &[String]) -> String {
    let content = sudoers_content(username, commands);
    format!(
        "echo '### [target] sudo commands'
mkdir -p /etc/sudoers.d
cat > {SUDOERS_DEST} <<'SILICONBOX_SUDO_EOF'
{content}SILICONBOX_SUDO_EOF
chown 0:0 {SUDOERS_DEST}
chmod 440 {SUDOERS_DEST}
if command -v visudo >/dev/null 2>&1; then
    visudo -cf {SUDOERS_DEST} >/dev/null
fi
"
    )
}

/// Username from the VM user's `useradd` line in a generated installer.
fn username_from_install(text: &str) -> Option<String> {
    for line in text.lines() {
        let Some(pos) = line.find("useradd ") else {
            continue;
        };
        let after = &line[pos + "useradd ".len()..];
        let Some(candidate) = after
            .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '>' | '<'))
            .filter(|token| !token.is_empty())
            .next_back()
        else {
            continue;
        };
        if valid_username(candidate) {
            return Some(candidate.to_string());
        }
    }
    None
}

/// Figure out the VM user from `vm.conf` or the generated installer.
pub fn detect_vm_username(dir: &Path) -> Option<String> {
    if let Some(username) = read_run_config(dir).username {
        return Some(username);
    }
    let install = fs::read_to_string(dir.join("install-vm.sh")).ok()?;
    username_from_install(&install)
}

/// Generate `edit-sudo-vm.sh`: rewrites the VM's sudoers drop-in offline.
pub fn generate_edit_sudo(
    disk: &str,
    username: &str,
    commands: &[String],
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    if !valid_username(username) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid VM username",
        ));
    }
    let normalized = sudo_commands_from_input(&commands.join(", "))
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    let content = sudoers_content(username, &normalized);
    let guest = EDIT_SUDO_GUEST_TEMPLATE
        .replace("@USERNAME@", username)
        .replace("@SUDOERS_CONTENT@", content.trim_end());

    let script = EDIT_SUDO_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@DISK@", disk)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@GUEST_EDIT_SUDO@", &guest)
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end());

    let path = out.join("edit-sudo-vm.sh");
    fs::write(&path, script)?;
    make_executable(&path)?;
    Ok(path)
}

/// Generate `edit-ssh-vm.sh`: sets the VM user's SSH key offline.
pub fn generate_edit_ssh(
    disk: &str,
    setup: &SshKeySetup,
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    let guest = EDIT_SSH_GUEST_TEMPLATE.replace(
        "@SSH_SETUP@",
        &ssh_key_body(setup, "\"$MNT$TARGET_HOME/.ssh\"", "$TARGET_OWNER", "").trim_end(),
    );

    let script = EDIT_SSH_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@DISK@", disk)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end())
        .replace("@GUEST_EDIT_SSH@", &guest);

    let path = out.join("edit-ssh-vm.sh");
    fs::write(&path, script)?;
    set_script_mode(&path, matches!(setup, SshKeySetup::Import { .. }))?;
    Ok(path)
}

/// Generate `extract-vm.sh`: copies a file/folder out of the VM image.
pub fn generate_extract(
    disk: &str,
    path: &str,
    dest: &Path,
    command: &str,
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    let command = if command.trim().is_empty() {
        DEFAULT_EXTRACT_COMMAND
    } else {
        command
    };

    // the space check only makes sense for the default full copy
    let space_check = if command == DEFAULT_EXTRACT_COMMAND {
        r####"if [ -n "$AVAIL" ] && [ "$SIZE" -gt "$AVAIL" ]; then
    echo "### EXTRACT_NO_SPACE need=$SIZE available=$AVAIL"
    umount "$OUT" || true
    umount "$MNT" || true
    exit 1
fi"####
    } else {
        ""
    };

    let guest = EXTRACT_GUEST_TEMPLATE
        .replace("@EXTRACT_PATH_Q@", &shell_quote(&format!("/mnt{path}")))
        .replace("@EXTRACT_PATH@", &shell_quote(path))
        .replace("@EXTRACT_COMMAND_Q@", &shell_quote(command))
        .replace("@SPACE_CHECK@", space_check);

    let script = EXTRACT_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@DEST@", &shell_quote(&dest.display().to_string()))
        .replace("@GUEST_EXTRACT@", guest.trim_end())
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end())
        // fills IMAGE_NAME in the guest as well
        .replace("@DISK@", disk);

    let file = out.join("extract-vm.sh");
    fs::write(&file, script)?;
    make_executable(&file)?;
    Ok(file)
}

/// Generate `inject-vm.sh`: copies host files into the VM image.
pub fn generate_inject(
    disk: &str,
    items: &[String],
    dest: &str,
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    let mut virtfs = String::new();
    let mut mounts = String::new();
    let mut copies = String::new();
    let mut unmounts = String::new();

    for (index, item) in items.iter().enumerate() {
        let path = Path::new(item);
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("/"));
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();

        // QEMU's option parser splits on commas: a comma in the shared
        // folder path must be doubled to reach QEMU as one comma
        virtfs.push_str(&format!(
            "  -virtfs local,path={},mount_tag=src{index},security_model=none \\\n",
            shell_quote(&parent.display().to_string().replace(',', ",,"))
        ));
        mounts.push_str(&format!(
            "mkdir -p /src{index}\nmount -t 9p -o trans=virtio,version=9p2000.L src{index} /src{index}\n"
        ));
        copies.push_str(&format!(
            "cp -a /src{index}/{} \"$MNT$DEST\"/ || echo 'warning: failed to copy #{}'\n",
            shell_quote(&name),
            index
        ));
        unmounts.push_str(&format!("umount /src{index}\n"));
    }

    let guest = INJECT_GUEST_TEMPLATE
        .replace("@DEST_Q@", &shell_quote(dest))
        .replace("@MOUNTS@", mounts.trim_end())
        .replace("@COPIES@", copies.trim_end())
        .replace("@UNMOUNTS@", unmounts.trim_end());

    let script = INJECT_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@VIRTFS@", virtfs.trim_end())
        .replace("@GUEST_INJECT@", guest.trim_end())
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end())
        .replace("@DISK@", disk);

    let file = out.join("inject-vm.sh");
    fs::write(&file, script)?;
    make_executable(&file)?;
    Ok(file)
}

fn make_executable(path: &Path) -> io::Result<()> {
    set_file_mode(path, 0o755)
}

/// Scripts that embed a private SSH key are only readable by their owner.
fn set_script_mode(path: &Path, embeds_private_key: bool) -> io::Result<()> {
    set_file_mode(path, if embeds_private_key { 0o700 } else { 0o755 })
}

fn set_file_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// The ISO folder as a shell literal for the templates.
fn iso_dir_literal(dir: &Path) -> String {
    shell_quote(&dir.display().to_string())
}

/// Where the ISO lives when the ISO folder setting is empty.
pub fn default_iso_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("silicon-box")
}

/// Parse the build date out of an archiso UUID such as
/// `2026-12-01-16-10-24-00` (the fields are the date, zero padded).
pub fn iso_date_from_uuid(uuid: &str) -> Option<String> {
    let fields: Vec<&str> = uuid.split('-').collect();
    if fields.len() < 3 {
        return None;
    }
    let (year, month, day) = (fields[0], fields[1], fields[2]);
    if year.len() != 4 || month.len() != 2 || day.len() != 2 {
        return None;
    }
    if !year
        .chars()
        .chain(month.chars())
        .chain(day.chars())
        .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!("{year}.{month}.{day}"))
}

/// Build date of the local ISO, read from the archiso UUID embedded in its
/// boot config (falls back to the volume label for very old ISOs).
pub fn iso_build_date(path: &Path) -> Option<String> {
    let output = Command::new("bsdtar")
        .arg("-xOf")
        .arg(path)
        .arg("loader/entries/01-archiso-linux.conf")
        .output()
        .ok()?;
    if output.status.success() {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(uuid) = text
            .split("archisosearchuuid=")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
        {
            if let Some(date) = iso_date_from_uuid(uuid) {
                return Some(date);
            }
        }
    }

    // ARCH_202612 style label: only the month is known
    let output = Command::new("blkid")
        .args(["-o", "value", "-s", "LABEL"])
        .arg(path)
        .output()
        .ok()?;
    let label = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let rest = label.strip_prefix("ARCH_")?;
    if rest.len() != 6 || !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!("{}.{}", &rest[..4], &rest[4..]))
}

/// Newest `archlinux-YYYY.MM.DD-x86_64.iso` date in a mirror listing.
pub fn latest_iso_date(listing: &str) -> Option<String> {
    let marker = "archlinux-";
    let mut latest: Option<String> = None;
    let mut rest = listing;
    while let Some(pos) = rest.find(marker) {
        let candidate = &rest[pos + marker.len()..];
        if let Some(end) = candidate.find("-x86_64.iso") {
            let stamp = &candidate[..end];
            if is_date_stamp(stamp) && latest.as_deref().map(|l| stamp > l).unwrap_or(true) {
                latest = Some(stamp.to_string());
            }
        }
        rest = candidate;
    }
    latest
}

fn is_date_stamp(stamp: &str) -> bool {
    let parts: Vec<&str> = stamp.split('.').collect();
    parts.len() == 3
        && parts[0].len() == 4
        && parts[1].len() == 2
        && parts[2].len() == 2
        && parts
            .iter()
            .all(|part| part.chars().all(|c| c.is_ascii_digit()))
}

/// Move the ISO from one folder to another. Returns the new path when a
/// file was moved, None when there was nothing to move. A cross-device
/// rename fails - fall back to copy + delete.
pub fn move_iso(from_dir: &Path, to_dir: &Path) -> io::Result<Option<PathBuf>> {
    let from = from_dir.join(ISO_NAME);
    if !from.is_file() {
        return Ok(None);
    }
    let to = to_dir.join(ISO_NAME);
    if from == to {
        return Ok(None);
    }
    fs::create_dir_all(to_dir)?;
    if to.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", to.display()),
        ));
    }
    if fs::rename(&from, &to).is_err() {
        fs::copy(&from, &to)?;
        fs::remove_file(&from)?;
    }
    Ok(Some(to))
}

/// Name for the ISO that is swapped out: `<iso>.old-<date>`, numbered if
/// that name is taken already.
pub fn old_iso_path(iso_dir: &Path, date: &str) -> PathBuf {
    let base = format!("{ISO_NAME}.old-{date}");
    let mut candidate = iso_dir.join(&base);
    let mut n = 1;
    while candidate.exists() {
        candidate = iso_dir.join(format!("{base}-{n}"));
        n += 1;
    }
    candidate
}

/// Today as YYYY.MM.DD (uses the local clock via the Unix epoch).
pub fn today_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    format!("{year:04}.{month:02}.{day:02}")
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Write `update-iso.sh`: downloads the new ISO next to the old one and only
/// swaps them after the download finished.
pub fn generate_update_iso(iso_dir: &Path, old_path: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(iso_dir)?;
    let script = UPDATE_ISO_TEMPLATE
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@OLD_ISO@", &shell_quote(&old_path.display().to_string()));
    let path = iso_dir.join("update-iso.sh");
    fs::write(&path, script)?;
    make_executable(&path)?;
    Ok(path)
}

/// Generate `expand-vm.sh` for an existing VM image.
pub fn generate_expand(
    disk: &str,
    total_gib: u64,
    iso_dir: &Path,
    out: &Path,
) -> io::Result<PathBuf> {
    let script = EXPAND_TEMPLATE
        .replace("@VM_NAME@", VM_NAME)
        .replace("@DISK@", disk)
        .replace("@DISK_SIZE@", &format!("{total_gib}G"))
        .replace("@ISO_NAME@", ISO_NAME)
        .replace("@ISO_URL@", ISO_URL)
        .replace("@ISO_DIR@", &iso_dir_literal(iso_dir))
        .replace("@GUEST_EXPAND@", EXPAND_GUEST_TEMPLATE.trim_end())
        .replace("@DRIVER@", DRIVER_TEMPLATE.trim_end());

    let path = out.join("expand-vm.sh");
    fs::write(&path, script)?;
    make_executable(&path)?;
    Ok(path)
}

fn network_setup(net: NetMode) -> String {
    if !net.needs_network() {
        return String::new();
    }
    r#"echo '### [target] networking'
mkdir -p /etc/systemd/network
cat > /etc/systemd/network/20-wired.network <<'EOF'
[Match]
Type=ether

[Network]
DHCP=yes
EOF
systemctl enable systemd-networkd.service
systemctl enable systemd-resolved.service
"#
    .to_string()
}

fn wireless_setup(net: NetMode) -> String {
    if !net.needs_network() {
        return String::new();
    }
    r#"echo '### [target] wireless'
systemctl enable iwd.service
mkdir -p /etc/iwd
cat > /etc/iwd/main.conf <<'EOF'
[General]
EnableNetworkConfiguration=true
EOF
"#
    .to_string()
}

fn nftables_setup(net: NetMode) -> String {
    let rules = match net {
        NetMode::InternetOnly => INTERNET_ONLY_RULES,
        NetMode::LanOnly => LAN_ONLY_RULES,
        _ => return String::new(),
    };
    format!(
        "echo '### [target] firewall'\ncat > /etc/nftables.conf <<'NFT_EOF'\n{rules}\nNFT_EOF\nchown 0:0 /etc/nftables.conf\nchmod 600 /etc/nftables.conf\nchattr +i /etc/nftables.conf\nsystemctl enable nftables.service\n"
    )
}

/// Install extra packages one by one inside the VM: try the official repos
/// first, fall back to the AUR (building yay on demand), skip on failure.
fn package_setup(packages: &[PackageCheck], username: &str) -> String {
    if packages.is_empty() {
        return "echo '### [target] extra packages: none'\n".to_string();
    }

    let mut script = String::from("echo '### [target] extra packages'\n");
    script.push_str(&format!(
        r#"ensure_yay() {{
    if ! command -v yay >/dev/null; then
        echo '### [target] building yay for AUR packages'
        sudo -u {username} -H bash -c 'rm -rf /tmp/yay && git clone --depth 1 https://aur.archlinux.org/yay.git /tmp/yay && cd /tmp/yay && makepkg -si --noconfirm' || echo 'warning: yay failed to build'
    fi
}}
"#
    ));
    for package in packages {
        script.push_str(&format!(
            "pacman -S --noconfirm --needed {name} || {{ ensure_yay; sudo -u {username} -H yay -S --noconfirm --needed {name}; }} || echo 'warning: {name} failed to install'\n",
            name = shell_quote(&package.name),
        ));
    }
    script
}

/// Whether OpenSSH would try this key name automatically. Any other name
/// needs an `IdentityFile` entry in `~/.ssh/config`.
pub fn ssh_needs_identity_file(name: &str) -> bool {
    !matches!(
        name,
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "id_ecdsa_sk" | "id_ed25519_sk"
    )
}

/// The OpenSSH config line for a non-standard key name.
pub fn ssh_identity_line(name: &str) -> String {
    let path = format!("~/.ssh/{name}");
    if path.chars().any(char::is_whitespace) || path.contains('"') {
        format!("IdentityFile \"{}\"", path.replace('"', "\\\""))
    } else {
        format!("IdentityFile {path}")
    }
}

/// Heredoc delimiter for an embedded SSH key that does not appear in any
/// of the key text lines.
fn ssh_heredoc_delimiter(private: &str, public: Option<&str>) -> String {
    let mut delimiter = String::from("SILICONBOX_SSH_KEY_EOF");
    while private
        .lines()
        .chain(public.into_iter().flat_map(str::lines))
        .any(|line| line.trim() == delimiter)
    {
        delimiter.push('_');
    }
    delimiter
}

fn heredoc_body(text: &str) -> String {
    let mut text = text.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Shell snippet that prepares `.ssh` and installs/creates the key.
/// `ssh_dir` and `owner` are shell expressions; `keygen_prefix` lets the
/// target install create the key as the VM user.
fn ssh_key_body(setup: &SshKeySetup, ssh_dir: &str, owner: &str, keygen_prefix: &str) -> String {
    let mut script = format!(
        "SSH_DIR={ssh_dir}\ninstall -d -m 700 \"$SSH_DIR\"\nchmod 700 \"$SSH_DIR\"\nchown {owner} \"$SSH_DIR\"\n"
    );
    match setup {
        SshKeySetup::None => script,
        SshKeySetup::Create => {
            script.push_str(&format!(
                "if [ ! -f \"$SSH_DIR/id_ed25519\" ]; then\n    {keygen_prefix}ssh-keygen -q -t ed25519 -N '' -C 'silicon-box' -f \"$SSH_DIR/id_ed25519\"\nfi\nchmod 600 \"$SSH_DIR/id_ed25519\"\nchmod 644 \"$SSH_DIR/id_ed25519.pub\"\nchown {owner} \"$SSH_DIR/id_ed25519\" \"$SSH_DIR/id_ed25519.pub\"\n"
            ));
            script
        }
        SshKeySetup::Import {
            name,
            private,
            public,
        } => {
            let quoted = shell_quote(name);
            let key = format!("\"$SSH_DIR\"/{quoted}");
            let pub_key = format!("\"$SSH_DIR\"/{}.pub", shell_quote(name));
            let delimiter = ssh_heredoc_delimiter(private, public.as_deref());
            script.push_str(&format!(
                "cat > {key} <<'{delimiter}'\n{}{delimiter}\nchmod 600 {key}\nchown {owner} {key}\n",
                heredoc_body(private),
            ));
            if let Some(public) = public {
                script.push_str(&format!(
                    "cat > {pub_key} <<'{delimiter}'\n{}{delimiter}\nchmod 644 {pub_key}\nchown {owner} {pub_key}\n",
                    heredoc_body(public),
                ));
            }
            if ssh_needs_identity_file(name) {
                let line = ssh_identity_line(name);
                script.push_str(&format!(
                    "ssh_config=\"$SSH_DIR/config\"\ngrep -qxF -- {line_q} \"$ssh_config\" 2>/dev/null || printf '%s\\n' {line_q} >> \"$ssh_config\"\nchmod 600 \"$ssh_config\"\nchown {owner} \"$ssh_config\"\n",
                    line_q = shell_quote(&line),
                ));
            }
            script
        }
    }
}

fn ssh_target_setup(options: &Options) -> String {
    if options.ssh_key == SshKeySetup::None {
        return String::new();
    }
    let ssh_dir = shell_quote(&format!("/home/{}/.ssh", options.username));
    let owner = format!("{}:", options.username);
    let keygen_prefix = format!("sudo -u {} -H ", options.username);
    format!(
        "echo '### [target] ssh key'\n{}",
        ssh_key_body(&options.ssh_key, &ssh_dir, &owner, &keygen_prefix)
    )
}

/// Write the host's global git config into the VM user's home. A failure
/// only warns: the VM install must still succeed.
fn git_setup(options: &Options) -> String {
    if !options.git {
        return String::new();
    }
    let mut script = String::from("echo '### [target] git'\n");
    let Some(config) = options
        .git_config
        .as_deref()
        .filter(|text| !text.trim().is_empty())
    else {
        return script;
    };
    let delimiter = heredoc_delimiter(config);
    let mut text = config.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    script.push_str(&format!(
        "cat > /home/{user}/.gitconfig <<'{delimiter}' || echo '!! git config was not copied into the VM - use Inject to add it'\n{text}{delimiter}\nchown {user}:{user} /home/{user}/.gitconfig 2>/dev/null || true\n",
        user = options.username
    ));
    script
}

/// A heredoc delimiter that does not appear in the config text.
fn heredoc_delimiter(text: &str) -> String {
    let mut delimiter = String::from("SILICONBOX_GITCONFIG_EOF");
    while text.lines().any(|line| line.trim() == delimiter) {
        delimiter.push('_');
    }
    delimiter
}

/// Free the space used by cached packages (and the yay build dir) once
/// everything is installed. Failures only warn.
fn cache_cleanup(options: &Options) -> String {
    if !options.clean_cache {
        return String::new();
    }
    format!(
        r#"echo '### [target] cleaning the package cache'
if command -v yay >/dev/null; then
    sudo -u {user} -H yay -Sc --noconfirm || true
fi
pacman -Sc --noconfirm || true
rm -rf /tmp/yay
"#,
        user = options.username
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packages::Source;

    fn options(net: NetMode) -> Options {
        Options {
            disk_gib: 10,
            memory_gib: 4,
            net,
            username: "opencode".into(),
            password: "opencode".into(),
            root_password: "hunter2".into(),
            autologin: true,
            packages: Vec::new(),
            script_name: "run-10GB-I.sh".into(),
            gui: false,
            editor: Editor::Vim,
            tool: Some(PackageCheck {
                name: "opencode".into(),
                source: Source::Official,
            }),
            disk_name: "vm.qcow2".into(),
            iso_dir: default_iso_dir(),
            git: false,
            git_config: None,
            git_ssh: false,
            ssh_key: SshKeySetup::None,
            clean_cache: false,
            sudo_commands: sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap(),
        }
    }

    fn out_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn usb() -> UsbDevice {
        UsbDevice {
            vendor: "045e".into(),
            product: "02c4".into(),
            name: "Microsoft Corp. Xbox NUI Sensor".into(),
            bus: "4".into(),
            port: "6".into(),
            speed: "5000".into(),
        }
    }

    #[test]
    fn internet_only_blocks_lan() {
        let dir = out_dir("internet");
        let files = generate(&options(NetMode::InternetOnly), &[], &dir).unwrap();
        assert_eq!(files.len(), 2);

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("192.168.0.0/16"));
        assert!(install.contains("nftables.service"));
        assert!(install.contains("10G"));
        assert!(install.contains("iwd.service"));
        // the service is enabled, so the package must be installed too
        assert!(install.contains(" iwd "));
        assert!(install.contains("linux-firmware"));
        assert!(install.contains("--autologin opencode"));
        assert!(install.contains("hunter2"));

        let run = fs::read_to_string(dir.join("run-10GB-I.sh")).unwrap();
        assert!(run.contains("virtio-net-pci"));
        assert!(!run.contains("usb-host"));
        assert!(!dir.join(USB_HELPER).exists());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn guest_account_has_restricted_sudo_and_immutable_firewall() {
        let dir = out_dir("hardening");
        generate(&options(NetMode::InternetOnly), &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("useradd -m -s /bin/bash opencode"));
        assert!(!install.contains("-G wheel"));
        assert!(!install.contains("NOPASSWD"));
        assert!(!install.contains("/etc/sudoers.d/10-"));
        assert!(install.contains("/etc/sudoers.d/20-silicon-box"));
        assert!(install.contains(
            "opencode ALL=(root) /usr/bin/poweroff, /usr/bin/shutdown"
        ));
        assert!(install.contains("chmod 440 /etc/sudoers.d/20-silicon-box"));
        assert!(install.contains("visudo -cf /etc/sudoers.d/20-silicon-box"));
        assert!(install.contains(
            "chown 0:0 /etc/nftables.conf\nchmod 600 /etc/nftables.conf\nchattr +i /etc/nftables.conf"
        ));
        let conf = fs::read_to_string(dir.join("vm.conf")).unwrap();
        assert!(conf.contains("user=opencode"));
        assert!(conf.contains("sudo=/usr/bin/poweroff, /usr/bin/shutdown"));

        // Edit connectivity lifts the immutable flag and restores it
        let iso = dir.join("isos");
        let edit = generate_edit_net("vm.qcow2", NetMode::LanOnly, &iso, &dir).unwrap();
        let text = fs::read_to_string(&edit).unwrap();
        assert!(text.contains("chattr -i \"$MNT/etc/nftables.conf\""));
        assert!(text.contains("chown 0:0 \"$MNT/etc/nftables.conf\""));
        assert!(text.contains("chmod 600 \"$MNT/etc/nftables.conf\""));
        assert!(text.contains("chattr +i \"$MNT/etc/nftables.conf\""));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(&edit)
            .output()
            .unwrap();
        assert!(out.status.success());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn no_network_omits_nic_and_firewall() {
        let dir = out_dir("none");
        let mut opts = options(NetMode::None);
        opts.autologin = false;
        generate(&opts, &[], &dir).unwrap();

        let run = fs::read_to_string(dir.join("run-10GB-I.sh")).unwrap();
        assert!(!run.contains("netdev"));

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains("nftables.service"));
        assert!(!install.contains("iwd.service"));
        assert!(!install.contains(" iwd "));
        assert!(!install.contains("--autologin"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lan_only_drops_public_instead() {
        let dir = out_dir("lan");
        generate(&options(NetMode::LanOnly), &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("ip daddr != { 10.0.0.0/8"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn usb_devices_are_passed_through() {
        let dir = out_dir("usb");
        let device = usb();
        generate(&options(NetMode::InternetAndLan), &[&device], &dir).unwrap();

        let run = fs::read_to_string(dir.join("run-10GB-I.sh")).unwrap();
        assert!(run.contains("usb-host,vendorid=0x045e,productid=0x02c4"));
        assert!(run.contains("qemu-xhci"));

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("usbutils libusb"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn usb_rules_and_helper_are_written() {
        let dir = out_dir("usbrules");
        let device = usb();
        generate(&options(NetMode::InternetAndLan), &[&device], &dir).unwrap();

        let rules = fs::read_to_string(dir.join(USB_RULES)).unwrap();
        assert!(rules.contains("VM \"vm\""));
        assert!(rules.contains("SUBSYSTEM==\"usb\""));
        assert!(rules.contains("ATTR{idVendor}==\"045e\""));
        assert!(rules.contains("ATTR{idProduct}==\"02c4\""));
        assert!(rules.contains("MODE=\"0666\""));

        let helper = fs::read_to_string(dir.join(USB_HELPER)).unwrap();
        assert!(helper.contains("DEST=\"/etc/udev/rules.d/99-silicon-box-vm.rules\""));
        assert!(helper.contains("udevadm control --reload-rules"));
        assert!(helper.contains("udevadm trigger --subsystem-match=usb"));
        assert!(helper.contains("--remove"));
        assert!(helper.contains("cannot use the passed-through USB devices"));
        // refuses to run (and touch /etc) without root
        assert!(helper.contains("if [ \"$(id -u)\" -ne 0 ]"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn usb_rules_dedupe_and_empty_selection_is_inert() {
        let a = usb();
        let b = usb();
        let rules = usb_rules_content("vm", &[&a, &b]);
        assert_eq!(rules.matches("SUBSYSTEM==").count(), 1);

        let empty = usb_rules_content("vm", &[]);
        assert!(!empty.contains("SUBSYSTEM=="));
        assert!(empty.contains("VM \"vm\""));
    }

    #[test]
    fn usb_rule_name_comes_from_the_nickname() {
        assert_eq!(
            usb_rule_link_name("my vm/v1"),
            "99-silicon-box-my-vm-v1.rules"
        );
        assert_eq!(usb_rule_link_name("drobo"), "99-silicon-box-drobo.rules");
        assert_eq!(
            usb_rule_dest("drobo"),
            PathBuf::from("/etc/udev/rules.d/99-silicon-box-drobo.rules")
        );
    }

    #[test]
    fn passwords_are_shell_quoted() {
        assert_eq!(shell_quote("simple"), "'simple'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn packages_are_installed_one_by_one() {
        let dir = out_dir("packages");
        let mut opts = options(NetMode::InternetOnly);
        opts.packages = vec![
            PackageCheck {
                name: "git".into(),
                source: Source::Official,
            },
            PackageCheck {
                name: "paru".into(),
                source: Source::Aur,
            },
            PackageCheck {
                name: "nope".into(),
                source: Source::NotFound,
            },
        ];
        generate(&opts, &[], &dir).unwrap();

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("pacman -S --noconfirm --needed 'git'"));
        assert!(install.contains("makepkg -si --noconfirm"));
        assert!(install.contains("yay -S --noconfirm --needed 'paru'"));
        // every name is tried inside the VM, even ones the host could not verify
        assert!(install.contains("pacman -S --noconfirm --needed 'nope' || { ensure_yay;"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn generated_scripts_are_valid() {
        let dir = out_dir("syntax");
        let device = usb();
        let mut opts = options(NetMode::InternetOnly);
        opts.packages = vec![
            PackageCheck {
                name: "git".into(),
                source: Source::Official,
            },
            PackageCheck {
                name: "paru".into(),
                source: Source::Aur,
            },
        ];
        generate(&opts, &[&device], &dir).unwrap();

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        for placeholder in [
            "@VM_NAME@",
            "@GUEST_SETUP@",
            "@TARGET_SETUP@",
            "@USERNAME@",
            "@PASSWORD_Q@",
            "@PACKAGE_SETUP@",
            "@ISO_DIR@",
        ] {
            assert!(!install.contains(placeholder), "leftover {placeholder}");
        }
        // the inbox of the VM user exists right after the install
        assert!(install.contains("mkdir -p /home/opencode/inbox"));
        assert!(install.contains("chown opencode: /home/opencode/inbox"));

        let check = |name: &str, content: &str, program: &str, args: &[&str]| {
            let path = dir.join(name);
            fs::write(&path, content).unwrap();
            let out = std::process::Command::new(program)
                .args(args)
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name} failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };

        check(
            "run.sh",
            &fs::read_to_string(dir.join("run-10GB-I.sh")).unwrap(),
            "bash",
            &["-n"],
        );
        check("install.sh", &install, "bash", &["-n"]);
        check(
            "usb-rules.sh",
            &fs::read_to_string(dir.join(USB_HELPER)).unwrap(),
            "bash",
            &["-n"],
        );

        let guest = extract(&install, "SILICONBOX_GUEST_EOF");
        check("guest.sh", &guest, "bash", &["-n"]);
        let target = extract(&guest, "SILICONBOX_TARGET_EOF");
        check("target.sh", &target, "bash", &["-n"]);

        let driver = extract(&install, "SILICONBOX_DRIVER_EOF");
        check("driver.sh", &driver, "bash", &["-n"]);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_existing_run_config() {
        let dir = out_dir("readconfig");
        let script = "qemu-system-x86_64 \\\n  -netdev user,id=net0 \\\n  -device usb-host,vendorid=0x045e,productid=0x02c4 \\\n  -device usb-host,vendorid=0x1234,productid=0xabcd \\\n  -nographic\n";
        fs::write(dir.join("run-10GB-I.sh"), script).unwrap();

        let config = read_run_config(&dir);
        assert_eq!(
            config.usbs,
            vec![
                ("045e".to_string(), "02c4".to_string()),
                ("1234".to_string(), "abcd".to_string())
            ]
        );
        assert_eq!(config.net, Some(NetMode::InternetOnly));

        fs::write(dir.join("vm.conf"), "net=intranet\n").unwrap();
        assert_eq!(read_run_config(&dir).net, Some(NetMode::LanOnly));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn gui_tooling_is_installed() {
        let dir = out_dir("gui");
        let mut opts = options(NetMode::InternetOnly);
        opts.gui = true;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("weston mesa"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn connects_an_existing_launch_script() {
        let dir = out_dir("connect");
        fs::write(
            dir.join("mine.sh"),
            "#!/bin/bash\n# recovery: qemu-system-x86_64 -cdrom arch.iso\nexec qemu-system-x86_64 -nographic\n",
        )
        .unwrap();
        fs::write(
            dir.join("extract-vm.sh"),
            "qemu-system-x86_64 -cdrom a.iso\n",
        )
        .unwrap();
        assert_eq!(boot_scripts(&dir), vec!["mine.sh".to_string()]);

        set_run_script(&dir, "mine.sh").unwrap();
        assert_eq!(read_run_config(&dir).script, Some("mine.sh".to_string()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ignores_appliance_scripts_when_finding_the_launcher() {
        let dir = out_dir("launcher");
        fs::write(
            dir.join("extract-vm.sh"),
            "#!/bin/bash\n# generated by silicon-box\nqemu-system-x86_64 -cdrom arch.iso -nographic\n",
        )
        .unwrap();
        fs::write(
            dir.join("edit-ssh-vm.sh"),
            "#!/bin/bash\nqemu-system-x86_64 -cdrom arch.iso -nographic\n",
        )
        .unwrap();
        fs::write(
            dir.join("opencode-xb1.sh"),
            "#!/bin/bash\nqemu-system-x86_64 -netdev user,id=net0 -drive file=vm.qcow2 -nographic\n",
        )
        .unwrap();

        // the appliance script must not be picked, and the hand-written
        // script is not marked as generated by this tool
        let config = read_run_config(&dir);
        assert!(config.script.is_none());
        assert_eq!(config.net, Some(NetMode::InternetOnly));

        fs::write(
            dir.join("run-10GB-I.sh"),
            "#!/bin/bash\n# Boot the opencode-vm VM (generated by silicon-box)\nqemu-system-x86_64 -drive file=vm.qcow2 -nographic\n",
        )
        .unwrap();
        assert_eq!(
            read_run_config(&dir).script,
            Some("run-10GB-I.sh".to_string())
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn editor_choice_is_installed() {
        let dir = out_dir("editor");
        let mut opts = options(NetMode::InternetOnly);
        opts.editor = Editor::Neovim;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("neovim"));
        fs::remove_dir_all(&dir).unwrap();

        let dir = out_dir("editor-none");
        let mut opts = options(NetMode::InternetOnly);
        opts.editor = Editor::None;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains(" vim"));
        assert!(!install.contains("neovim"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shared_paths_survive_the_qemu_option_parser() {
        let dir = out_dir("comma");
        let iso = dir.join("isos");
        // a folder whose name has a comma and a space
        let shared = dir.join("my, shared");
        fs::create_dir_all(&shared).unwrap();
        let item = shared.join("file.txt");
        fs::write(&item, "hi").unwrap();

        generate_inject(
            "vm.qcow2",
            &[item.display().to_string()],
            "/home/sibox/inbox",
            &iso,
            &dir,
        )
        .unwrap();
        let script = fs::read_to_string(dir.join("inject-vm.sh")).unwrap();
        let virtfs = script
            .lines()
            .find(|line| line.contains("-virtfs local"))
            .unwrap();
        // the comma is doubled for QEMU
        assert!(virtfs.contains("my,, shared"), "{virtfs}");
        assert!(virtfs.trim_end().ends_with('\\'), "{virtfs}");
        // and the continuation is not glued to the next option
        assert!(!script.contains("\\  -fw_cfg"), "broken line continuation");
        assert!(script.contains("\n  -fw_cfg name=opt/siliconbox/guest"));

        let dest = dir.join("out, dir");
        fs::create_dir_all(&dest).unwrap();
        generate_extract(
            "vm.qcow2",
            "/etc",
            &dest,
            DEFAULT_EXTRACT_COMMAND,
            &iso,
            &dir,
        )
        .unwrap();
        let script = fs::read_to_string(dir.join("extract-vm.sh")).unwrap();
        assert!(script.contains("DEST_QEMU=${DEST//,/,,}"));
        assert!(script.contains("path=\"$DEST_QEMU\""));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn script_names_are_unique() {
        assert_eq!(
            default_script_name(10, NetMode::InternetOnly),
            "run-10GB-I.sh"
        );
        assert_eq!(
            default_script_name(8, NetMode::InternetAndLan),
            "run-8GB-A.sh"
        );
        assert_eq!(default_script_name(8, NetMode::LanOnly), "run-8GB-L.sh");
        assert_eq!(default_script_name(8, NetMode::None), "run-8GB-N.sh");

        assert_eq!(with_script_extension("demo"), "demo.sh");
        assert_eq!(with_script_extension("demo.sh"), "demo.sh");
        assert_eq!(with_script_extension("demo.SH"), "demo.SH.sh");

        let dir = out_dir("names");
        assert_eq!(unique_script_name(&dir, "run-10GB-I.sh"), "run-10GB-I.sh");
        fs::write(dir.join("run-10GB-I.sh"), "").unwrap();
        assert_eq!(unique_script_name(&dir, "run-10GB-I.sh"), "run-10GB-I-1.sh");
        fs::write(dir.join("run-10GB-I-1.sh"), "").unwrap();
        assert_eq!(unique_script_name(&dir, "run-10GB-I.sh"), "run-10GB-I-2.sh");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn disk_and_qemu_name_follow_the_nickname() {
        let dir = out_dir("nickname");
        let mut opts = options(NetMode::None);
        opts.disk_name = "rust-vm.qcow2".into();
        opts.script_name = "run-10GB-N.sh".into();
        generate(&opts, &[], &dir).unwrap();

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("DISK=rust-vm.qcow2"));
        assert!(install.contains("-name rust-vm-install"));
        assert!(!install.contains("DISK=vm.qcow2"));

        let run = fs::read_to_string(dir.join("run-10GB-N.sh")).unwrap();
        assert!(run.contains("-name rust-vm"));
        assert!(run.contains("file=rust-vm.qcow2"));

        for (name, content) in [("install.sh", &install), ("run.sh", &run)] {
            let path = dir.join(name);
            fs::write(&path, content).unwrap();
            let out = std::process::Command::new("bash")
                .args(["-n"])
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name} failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn run_config_roundtrip() {
        let dir = out_dir("roundtrip");
        let device = usb();
        write_run_script(
            &dir,
            "run-10GB-L.sh",
            NetMode::LanOnly,
            &[&device],
            "vm.qcow2",
            6,
        )
        .unwrap();
        set_vm_sudo_settings(
            &dir,
            "opencode",
            &sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap(),
        )
        .unwrap();

        let config = read_run_config(&dir);
        assert_eq!(config.net, Some(NetMode::LanOnly));
        assert_eq!(config.memory_gib, Some(6));
        assert_eq!(config.usbs, vec![("045e".to_string(), "02c4".to_string())]);
        assert_eq!(config.script, Some("run-10GB-L.sh".to_string()));
        assert_eq!(config.username.as_deref(), Some("opencode"));
        assert_eq!(
            config.sudo_commands,
            Some(sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap())
        );
        let script = fs::read_to_string(dir.join("run-10GB-L.sh")).unwrap();
        assert!(script.contains("file=vm.qcow2"));
        assert!(script.contains("-m 6G"));
        assert!(script.contains("usb-host,vendorid=0x045e,productid=0x02c4"));

        // rewriting the launch script and changing the connected script keep
        // the user and sudo metadata
        write_run_script(
            &dir,
            "run-10GB-L.sh",
            NetMode::InternetOnly,
            &[],
            "vm.qcow2",
            8,
        )
        .unwrap();
        set_run_script(&dir, "mine.sh").unwrap();
        let config = read_run_config(&dir);
        assert_eq!(config.username.as_deref(), Some("opencode"));
        assert_eq!(
            config.sudo_commands,
            Some(sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap())
        );
        assert_eq!(
            vm_conf_entries(&dir).iter().find(|(key, _)| key == "disk").unwrap().1,
            "vm.qcow2"
        );
        // an explicit empty list is preserved separately from a missing key
        set_vm_sudo_settings(&dir, "opencode", &[]).unwrap();
        let config = read_run_config(&dir);
        assert_eq!(config.sudo_commands, Some(Vec::new()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sudo_commands_parse_and_render_safely() {
        assert_eq!(
            sudo_commands_from_input(" poweroff, shutdown, poweroff ").unwrap(),
            vec!["/usr/bin/poweroff", "/usr/bin/shutdown"]
        );
        assert_eq!(
            sudo_commands_from_input("/usr/bin/systemctl restart foo").unwrap(),
            vec!["/usr/bin/systemctl restart foo"]
        );
        assert_eq!(sudo_commands_from_input(" , ").unwrap(), Vec::<String>::new());
        assert_eq!(
            format_sudo_commands(&["/usr/bin/poweroff".into()]),
            "/usr/bin/poweroff"
        );
        for bad in [
            "poweroff; reboot",
            "poweroff && reboot",
            "poweroff # comment",
            "/usr/bin/../bin/poweroff",
            "/usr/bin/*",
            "foo/bar",
            "poweroff\nreboot",
            "poweroff, /usr/bin/shutdown #x",
        ] {
            assert!(
                sudo_commands_from_input(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
        assert!(valid_username("opencode"));
        assert!(!valid_username("root"));
        assert!(!valid_username("-bad"));
        assert!(!valid_username("bad name"));
        assert!(!valid_username("bad;name"));

        let content = sudoers_content(
            "opencode",
            &sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap(),
        );
        assert!(content.contains("opencode ALL=(root) /usr/bin/poweroff, /usr/bin/shutdown"));
        assert!(!content.contains("NOPASSWD"));
        let empty = sudoers_content("opencode", &[]);
        assert!(empty.contains("# Generated by silicon-box"));
        assert!(!empty.contains("ALL=(root)"));
    }

    #[test]
    fn custom_and_empty_sudo_lists_are_written_into_the_installer() {
        let dir = out_dir("custom-sudo");
        let mut opts = options(NetMode::InternetOnly);
        opts.username = "alice".into();
        opts.sudo_commands = sudo_commands_from_input("poweroff, /usr/bin/systemctl restart foo").unwrap();
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains(
            "alice ALL=(root) /usr/bin/poweroff, /usr/bin/systemctl restart foo"
        ));
        assert!(!install.contains("/usr/bin/shutdown"));
        let conf = fs::read_to_string(dir.join("vm.conf")).unwrap();
        assert!(conf.contains("user=alice"));
        assert!(conf.contains("sudo=/usr/bin/poweroff, /usr/bin/systemctl restart foo"));
        fs::remove_dir_all(&dir).unwrap();

        // an explicitly empty list gets a comment-only sudoers file so it is
        // distinct from an older VM that never had one
        let dir = out_dir("empty-sudo");
        let mut opts = options(NetMode::InternetOnly);
        opts.sudo_commands = Vec::new();
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("# Generated by silicon-box - allowed sudo commands for opencode"));
        assert!(!install.contains("ALL=(root)"));
        assert!(install.contains("chmod 440 /etc/sudoers.d/20-silicon-box"));
        let conf = fs::read_to_string(dir.join("vm.conf")).unwrap();
        assert!(conf.contains("user=opencode"));
        assert!(conf.contains("sudo=\n"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn detects_username_from_installer_and_edits_sudoers_offline() {
        let dir = out_dir("edit-sudo");
        let iso = dir.join("isos");
        let commands = sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap();
        let path = generate_edit_sudo("vm.qcow2", "opencode", &commands, &iso, &dir).unwrap();
        assert_eq!(path.file_name().unwrap(), "edit-sudo-vm.sh");
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains("### [guest] mount"));
        assert!(script.contains("### [guest] sudoers"));
        assert!(script.contains("DISK=@DISK@") == false);
        assert!(script.contains("opencode ALL=(root) /usr/bin/poweroff, /usr/bin/shutdown"));
        assert!(script.contains("grep -q '^opencode:'"));
        assert!(script.contains("chmod 440 \"$DROPIN\""));
        for placeholder in ["@DISK@", "@USERNAME@", "@SUDOERS_CONTENT@", "@ISO_DIR@"] {
            assert!(!script.contains(placeholder), "leftover {placeholder}");
        }
        let outer = std::process::Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            outer.status.success(),
            "edit-sudo-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&outer.stderr)
        );
        let guest = extract(&script, "SILICONBOX_GUEST_EOF");
        let guest_file = dir.join("guest.sh");
        fs::write(&guest_file, guest).unwrap();
        let inner = std::process::Command::new("bash")
            .arg("-n")
            .arg(&guest_file)
            .output()
            .unwrap();
        assert!(
            inner.status.success(),
            "edit-sudo guest failed to parse:\n{}",
            String::from_utf8_lossy(&inner.stderr)
        );

        // an empty list still rewrites the file, removing the old rule
        let empty_path = generate_edit_sudo("vm.qcow2", "opencode", &[], &iso, &dir).unwrap();
        let empty = fs::read_to_string(empty_path).unwrap();
        assert!(empty.contains("# Generated by silicon-box - allowed sudo commands for opencode"));
        assert!(!empty.contains("opencode ALL=(root)"));

        // invalid values never reach a script
        assert_eq!(
            generate_edit_sudo("vm.qcow2", "bad;name", &commands, &iso, &dir)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            generate_edit_sudo("vm.qcow2", "opencode", &["bad;cmd".into()], &iso, &dir)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );

        // username fallback from an older VM's generated installer
        let old = out_dir("detect-user");
        fs::write(
            old.join("install-vm.sh"),
            "id -u opencode >/dev/null 2>&1 || useradd -m -s /bin/bash opencode\n",
        )
        .unwrap();
        assert_eq!(detect_vm_username(&old).as_deref(), Some("opencode"));
        // vm.conf metadata wins over the installer
        set_vm_sudo_settings(&old, "alice", &[]).unwrap();
        assert_eq!(detect_vm_username(&old).as_deref(), Some("alice"));
        fs::write(old.join("install-vm.sh"), "no account line\n").unwrap();
        assert_eq!(detect_vm_username(&old).as_deref(), Some("alice"));
        fs::remove_file(old.join("vm.conf")).unwrap();
        assert_eq!(detect_vm_username(&old), None);
        fs::remove_dir_all(&old).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn extract_script_is_generated() {
        let dir = out_dir("extract");
        let dest = dir.join("out");
        let path = generate_extract(
            "vm.qcow2",
            "/home/user/project",
            &dest,
            DEFAULT_EXTRACT_COMMAND,
            &dir,
            &dir,
        )
        .unwrap();
        let script = fs::read_to_string(&path).unwrap();

        assert!(script.contains("SRC='/mnt/home/user/project'"));
        assert!(script.contains("hostshare"));
        assert!(script.contains(&format!("DEST='{}'", dest.display())));
        assert!(script.contains("EXTRACT_NO_SPACE"));

        let check = |name: &str, content: &str| {
            let file = dir.join(name);
            fs::write(&file, content).unwrap();
            let out = std::process::Command::new("bash")
                .arg("-n")
                .arg(&file)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name} failed:\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        check("extract.sh", &script);
        check(
            "extract-guest.sh",
            &extract(&script, "SILICONBOX_GUEST_EOF"),
        );

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn parses_iso_versions() {
        assert_eq!(
            iso_date_from_uuid("2026-12-01-16-10-24-00"),
            Some("2026.12.01".into())
        );
        assert_eq!(iso_date_from_uuid("garbage"), None);
        assert_eq!(iso_date_from_uuid("2026-12-x"), None);

        let listing = r#"<a href="archlinux-2026.11.01-x86_64.iso">a</a>
<a href="archlinux-2026.12.01-x86_64.iso">b</a>
<a href="archlinux-bootstrap-2026.12.01-x86_64.tar.zst">c</a>
<a href="archlinux-x86_64.iso">d</a>"#;
        assert_eq!(latest_iso_date(listing), Some("2026.12.01".into()));
        assert_eq!(latest_iso_date("nothing here"), None);
    }

    #[test]
    fn moves_the_iso_between_folders() {
        let dir = out_dir("iso-move");
        let from = dir.join("from");
        let to = dir.join("to").join("nested");
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join(ISO_NAME), "iso").unwrap();

        assert_eq!(move_iso(&from, &to).unwrap(), Some(to.join(ISO_NAME)));
        assert!(!from.join(ISO_NAME).exists());
        assert_eq!(fs::read_to_string(to.join(ISO_NAME)).unwrap(), "iso");

        // nothing to move is fine
        assert_eq!(move_iso(&from, &to).unwrap(), None);

        // never overwrites an ISO that is already there
        fs::write(from.join(ISO_NAME), "iso").unwrap();
        assert!(move_iso(&from, &to).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn update_script_swaps_after_download() {
        let dir = out_dir("iso-update");
        let old = dir.join(format!("{ISO_NAME}.old-2026.12.22"));
        let path = generate_update_iso(&dir, &old).unwrap();
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains("$ISO_NAME.new"));
        assert!(script.contains(&old.display().to_string()));
        // the old ISO is renamed only after the download
        let download = script.find("curl").unwrap();
        let swap = script.find("swapping in the new ISO").unwrap();
        assert!(download < swap);
        assert!(!script.contains("@ISO_DIR@"));
        assert!(!script.contains("@OLD_ISO@"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dates_from_epoch_days() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19723), (2024, 1, 1));
        assert!(is_date_stamp("2026.12.01"));
        assert!(!is_date_stamp("2026.12"));
    }

    #[test]
    fn old_iso_names_are_unique() {
        let dir = out_dir("iso-old");
        let first = old_iso_path(&dir, "2026.12.22");
        assert_eq!(
            first.file_name().unwrap(),
            "archlinux-x86_64.iso.old-2026.12.22"
        );
        fs::write(&first, "").unwrap();
        let second = old_iso_path(&dir, "2026.12.22");
        assert_eq!(
            second.file_name().unwrap(),
            "archlinux-x86_64.iso.old-2026.12.22-1"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn update_rules_script_hardens_every_disk_offline() {
        let dir = out_dir("update-rules");
        let iso = dir.join("isos");
        let first = dir.join("vms/demo one/demo one.qcow2");
        let second = dir.join("vms/demo'two/demo'two.qcow2");
        let path = generate_update_rules(&[first.clone(), second.clone()], &iso, &dir).unwrap();
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains(&shell_quote(&first.display().to_string())));
        assert!(script.contains(&shell_quote(&second.display().to_string())));
        assert!(script.contains("-drive file=\"$DISK\",format=qcow2,if=virtio"));
        assert!(script.contains("qemu-img info"));
        assert!(!script.contains("@DISKS@"));
        assert!(!script.contains("@GUEST_UPDATE_RULES@"));
        assert!(!script.contains("@DRIVER@"));
        // the guest script removes the old sudo drop-ins and wheel membership,
        // adds the restricted default sudo rule when missing, preserves an
        // existing one, then restores the firewall ownership/mode/immutability
        assert!(script.contains("/etc/sudoers.d/10-*"));
        assert!(script.contains("wheel:"));
        assert!(script.contains("/etc/sudoers.d/20-silicon-box"));
        assert!(script.contains("/usr/bin/poweroff, /usr/bin/shutdown"));
        assert!(script.contains("if [ ! -f \"$SUDO_FILE\" ]"));
        assert!(script.contains("chmod 440 \"$SUDO_FILE\""));
        assert!(script.contains("visudo -cf \"$SUDO_FILE\""));
        assert!(script.contains("chattr -i \"$MNT/etc/nftables.conf\""));
        assert!(script.contains("chown 0:0 \"$MNT/etc/nftables.conf\""));
        assert!(script.contains("chmod 600 \"$MNT/etc/nftables.conf\""));
        assert!(script.contains("chattr +i \"$MNT/etc/nftables.conf\""));
        assert!(script.contains("### UPDATE_RULES_OK"));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "update-rules-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // the appliance script is never mistaken for the VM launcher
        fs::write(&path, "qemu-system-x86_64 -drive file=vm.qcow2\n").unwrap();
        assert!(read_run_config(&dir).script.is_none());

        let err = generate_update_rules(&[], &iso, &dir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn appliance_scripts_are_valid() {
        let dir = out_dir("appliance");
        let iso = dir.join("isos");
        let old = iso.join(format!("{ISO_NAME}.old-2026.12.22"));
        let files = vec![
            generate_expand("vm.qcow2", 20, &iso, &dir).unwrap(),
            generate_edit_net("vm.qcow2", NetMode::InternetOnly, &iso, &dir).unwrap(),
            generate_edit_sudo(
                "vm.qcow2",
                "opencode",
                &sudo_commands_from_input(DEFAULT_SUDO_INPUT).unwrap(),
                &iso,
                &dir,
            )
            .unwrap(),
            generate_edit_ssh(
                "vm.qcow2",
                &SshKeySetup::Import {
                    name: "id_ed25519".into(),
                    private: "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n".into(),
                    public: None,
                },
                &iso,
                &dir,
            )
            .unwrap(),
            generate_extract(
                "vm.qcow2",
                "/home/user",
                &dir.join("out"),
                DEFAULT_EXTRACT_COMMAND,
                &iso,
                &dir,
            )
            .unwrap(),
            generate_inject(
                "vm.qcow2",
                &[dir.display().to_string()],
                "/root/inbox",
                &iso,
                &dir,
            )
            .unwrap(),
            generate_update_iso(&iso, &old).unwrap(),
        ];
        for file in files {
            let out = std::process::Command::new("bash")
                .arg("-n")
                .arg(&file)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{} failed:\n{}",
                file.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            let script = fs::read_to_string(&file).unwrap();
            assert!(script.contains(&format!(
                "ISO_DIR={}",
                shell_quote(&iso.display().to_string())
            )));
            assert!(!script.contains("@ISO_DIR@"));
            // any script that boots QEMU does it headless, without a window
            if script.contains("qemu-system-x86_64") {
                assert!(
                    script.contains("-display none"),
                    "{} opens a QEMU window",
                    file.display()
                );
                assert!(
                    script.contains("-monitor none"),
                    "{} has a monitor",
                    file.display()
                );
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn git_config_is_written_into_the_vm() {
        let dir = out_dir("git-config");
        let mut opts = options(NetMode::InternetOnly);
        opts.git = true;
        opts.git_config = Some("[user]\n\tname = Test\n".into());
        generate(&opts, &[], &dir).unwrap();

        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("### [target] git'"));
        assert!(install.contains("cat > /home/opencode/.gitconfig <<'SILICONBOX_GITCONFIG_EOF'"));
        assert!(install.contains("chown opencode:opencode /home/opencode/.gitconfig"));
        assert!(install.contains("[user]\n\tname = Test\n"));
        // a copy failure warns, it never aborts the install
        assert!(install.contains("!! git config was not copied into the VM - use Inject"));

        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(dir.join("install-vm.sh"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "install-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_config_line_matching_the_delimiter_is_escaped() {
        let config = "before\nSILICONBOX_GITCONFIG_EOF\nafter\n";
        assert_eq!(heredoc_delimiter(config), "SILICONBOX_GITCONFIG_EOF_");
        assert_eq!(heredoc_delimiter("[user]\n"), "SILICONBOX_GITCONFIG_EOF");

        let dir = out_dir("git-config-collision");
        let mut opts = options(NetMode::InternetOnly);
        opts.git = true;
        opts.git_config = Some(config.into());
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("<<'SILICONBOX_GITCONFIG_EOF_'"));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(dir.join("install-vm.sh"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "install-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn openssh_is_installed_only_when_requested() {
        let dir = out_dir("git-ssh");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_ssh = true;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("pacman -S --noconfirm --needed 'openssh'"));

        // already in the extra packages: no duplicate
        let dir = out_dir("git-ssh-dup");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_ssh = true;
        opts.packages = vec![PackageCheck {
            name: "openssh".into(),
            source: Source::Official,
        }];
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert_eq!(
            install
                .matches("pacman -S --noconfirm --needed 'openssh'")
                .count(),
            1
        );

        let dir = out_dir("no-git-ssh");
        let opts = options(NetMode::InternetOnly);
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains("'openssh'"));
    }

    #[test]
    fn without_git_there_is_no_git_section() {
        let dir = out_dir("no-git");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_config = Some("[user]\n\tname = Test\n".into());
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains("### [target] git'"));
        assert!(!install.contains("gitconfig"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_package_cache_is_cleaned_only_when_asked() {
        let dir = out_dir("cache-clean");
        let mut opts = options(NetMode::InternetOnly);
        opts.clean_cache = true;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("### [target] cleaning the package cache'"));
        assert!(install.contains("yay -Sc --noconfirm"));
        assert!(install.contains("pacman -Sc --noconfirm"));
        assert!(install.contains("rm -rf /tmp/yay"));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(dir.join("install-vm.sh"))
            .output()
            .unwrap();
        assert!(out.status.success());
        fs::remove_dir_all(&dir).unwrap();

        let dir = out_dir("cache-keep");
        generate(&options(NetMode::InternetOnly), &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains("### [target] cleaning the package cache'"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ssh_key_helpers_and_identity_lines() {
        assert!(!ssh_needs_identity_file("id_ed25519"));
        assert!(!ssh_needs_identity_file("id_rsa"));
        assert!(ssh_needs_identity_file("deploy_key"));
        assert_eq!(
            ssh_identity_line("deploy_key"),
            "IdentityFile ~/.ssh/deploy_key"
        );
        assert_eq!(
            ssh_identity_line("my key"),
            "IdentityFile \"~/.ssh/my key\""
        );
        assert_eq!(ssh_identity_line("a\"b"), "IdentityFile \"~/.ssh/a\\\"b\"");

        assert_eq!(
            ssh_heredoc_delimiter("key\n", None),
            "SILICONBOX_SSH_KEY_EOF"
        );
        let private = "SILICONBOX_SSH_KEY_EOF\nSILICONBOX_SSH_KEY_EOF_\n";
        assert_eq!(
            ssh_heredoc_delimiter(private, Some("SILICONBOX_SSH_KEY_EOF__\n")),
            "SILICONBOX_SSH_KEY_EOF___"
        );
        assert_eq!(heredoc_body("abc"), "abc\n");
        assert_eq!(heredoc_body("abc\n"), "abc\n");
    }

    #[test]
    fn ssh_keys_are_written_into_the_vm() {
        let private =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        let public = "ssh-ed25519 AAAAC3Nza me@laptop\n";

        // imported: key and public key are embedded, quoted and protected
        let dir = out_dir("ssh-import");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_ssh = true;
        opts.ssh_key = SshKeySetup::Import {
            name: "custom key".into(),
            private: private.into(),
            public: Some(public.into()),
        };
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("### [target] ssh key"));
        assert!(install.contains("SSH_DIR='/home/opencode/.ssh'"));
        assert!(install.contains("install -d -m 700 \"$SSH_DIR\""));
        assert!(install.contains("chmod 700 \"$SSH_DIR\""));
        assert!(install.contains(
            "cat > \"$SSH_DIR\"/'custom key' <<'SILICONBOX_SSH_KEY_EOF'\n-----BEGIN OPENSSH PRIVATE KEY-----"
        ));
        assert!(install.contains(
            "cat > \"$SSH_DIR\"/'custom key'.pub <<'SILICONBOX_SSH_KEY_EOF'\nssh-ed25519"
        ));
        assert!(install.contains("chmod 600 \"$SSH_DIR\"/'custom key'"));
        assert!(install.contains("chmod 644 \"$SSH_DIR\"/'custom key'.pub"));
        assert!(install.contains("IdentityFile \"~/.ssh/custom key\""));
        assert!(install.contains("pacman -S --noconfirm --needed 'openssh'"));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(dir.join("install-vm.sh"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "install-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("install-vm.sh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
        }
        fs::remove_dir_all(&dir).unwrap();

        // created inside the VM
        let dir = out_dir("ssh-create");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_ssh = true;
        opts.ssh_key = SshKeySetup::Create;
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("### [target] ssh key"));
        assert!(install.contains(
            "sudo -u opencode -H ssh-keygen -q -t ed25519 -N '' -C 'silicon-box' -f \"$SSH_DIR/id_ed25519\""
        ));
        assert!(install.contains("chmod 600 \"$SSH_DIR/id_ed25519\""));
        assert!(install.contains("chmod 644 \"$SSH_DIR/id_ed25519.pub\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("install-vm.sh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o755);
        }
        fs::remove_dir_all(&dir).unwrap();

        // no key: no ssh section at all
        let dir = out_dir("ssh-none");
        generate(&options(NetMode::InternetOnly), &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(!install.contains("### [target] ssh key"));
        assert!(!install.contains("SSH_DIR="));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ssh_key_heredoc_delimiter_survives_collisions() {
        let private = "-----BEGIN OPENSSH PRIVATE KEY-----\nSILICONBOX_SSH_KEY_EOF\n@DRIVER@\n@GIT_SETUP@\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        let dir = out_dir("ssh-collision");
        let mut opts = options(NetMode::InternetOnly);
        opts.git_ssh = true;
        opts.ssh_key = SshKeySetup::Import {
            name: "id_ed25519".into(),
            private: private.into(),
            public: None,
        };
        generate(&opts, &[], &dir).unwrap();
        let install = fs::read_to_string(dir.join("install-vm.sh")).unwrap();
        assert!(install.contains("<<'SILICONBOX_SSH_KEY_EOF_'"));
        assert!(install.contains("SILICONBOX_SSH_KEY_EOF\n@DRIVER@\n@GIT_SETUP@\nAAAA"));
        assert!(!install.contains("IdentityFile"));
        // no public key file is written when only the private key exists
        assert!(!install.contains("id_ed25519.pub <<"));
        let out = std::process::Command::new("bash")
            .arg("-n")
            .arg(dir.join("install-vm.sh"))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "install-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edit_ssh_script_updates_the_vm_offline() {
        let dir = out_dir("edit-ssh");
        let iso = dir.join("isos");
        let private =
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n";
        let path = generate_edit_ssh(
            "vm.qcow2",
            &SshKeySetup::Import {
                name: "deploy".into(),
                private: private.into(),
                public: Some("ssh-ed25519 AAAA deploy\n".into()),
            },
            &iso,
            &dir,
        )
        .unwrap();
        assert_eq!(path.file_name().unwrap(), "edit-ssh-vm.sh");
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains("### [guest] ssh key"));
        assert!(script.contains("TARGET_USER="));
        assert!(script.contains("SSH_DIR=\"$MNT$TARGET_HOME/.ssh\""));
        assert!(script.contains("install -d -m 700 \"$SSH_DIR\""));
        assert!(script.contains("chmod 600 \"$SSH_DIR\"/'deploy'"));
        assert!(script.contains("chmod 644 \"$SSH_DIR\"/'deploy'.pub"));
        assert!(script.contains("IdentityFile ~/.ssh/deploy"));
        assert!(script.contains(private.trim_end()));
        assert!(!script.contains("@ISO_DIR@"));
        assert!(!script.contains("@DISK@"));
        assert!(!script.contains("@SSH_SETUP@"));
        let outer = std::process::Command::new("bash")
            .arg("-n")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            outer.status.success(),
            "edit-ssh-vm.sh failed to parse:\n{}",
            String::from_utf8_lossy(&outer.stderr)
        );
        let guest = extract(&script, "SILICONBOX_GUEST_EOF");
        let guest_file = dir.join("guest.sh");
        fs::write(&guest_file, guest).unwrap();
        let inner = std::process::Command::new("bash")
            .arg("-n")
            .arg(&guest_file)
            .output()
            .unwrap();
        assert!(
            inner.status.success(),
            "edit-ssh guest failed to parse:\n{}",
            String::from_utf8_lossy(&inner.stderr)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        fs::remove_dir_all(&dir).unwrap();

        // no key: only the .ssh folder is prepared
        let dir = out_dir("edit-ssh-none");
        let path = generate_edit_ssh("vm.qcow2", &SshKeySetup::None, &iso, &dir).unwrap();
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains("install -d -m 700 \"$SSH_DIR\""));
        assert!(!script.contains("ssh-keygen"));
        assert!(!script.contains("cat > \"$SSH_DIR\""));
        fs::remove_dir_all(&dir).unwrap();

        // create mode generates the key in the VM
        let dir = out_dir("edit-ssh-create");
        let path = generate_edit_ssh("vm.qcow2", &SshKeySetup::Create, &iso, &dir).unwrap();
        let script = fs::read_to_string(&path).unwrap();
        assert!(script.contains("ssh-keygen -q -t ed25519"));
        assert!(script.contains("chmod 700 \"$SSH_DIR\""));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    fn extract(text: &str, delim: &str) -> String {
        let start = format!("<<'{delim}'\n");
        let begin = text.find(&start).unwrap() + start.len();
        let end = text[begin..].find(&format!("\n{delim}")).unwrap() + begin;
        text[begin..end].to_string()
    }
}
