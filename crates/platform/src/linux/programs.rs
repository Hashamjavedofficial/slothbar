//! What ending a program needs to know on Linux.

use std::fs;

pub(crate) use crate::signals::{ask, force};

/// The parts of the usual desktops without which the session ends. A star stands for any ending.
pub(crate) const NEEDED: &[&str] = &[
    "systemd*",
    "(sd-pam)",
    "init",
    "login",
    "dbus-daemon",
    "dbus-broker*",
    "xorg",
    "xwayland",
    "xinit",
    "startx",
    "gdm*",
    "sddm*",
    "lightdm*",
    "gnome-session*",
    "gnome-shell",
    "mutter*",
    "kwin*",
    "plasma_session",
    "plasmashell",
    "ksmserver",
    "startplasma*",
    "xfce4-session",
    "xfwm4",
    "cinnamon",
    "cinnamon-sessio*",
    "mate-session",
    "marco",
    "lxqt-session",
    "lxsession",
    "openbox",
    "sway",
    "hyprland",
    "i3",
    "labwc",
    "weston",
    "wayfire",
    "niri",
    "river",
];

/// When a process started, in clock ticks since the computer started.
pub(crate) fn started(pid: u32) -> Option<u64> {
    stat(pid)?.split_ascii_whitespace().nth(19)?.parse().ok()
}

/// A kernel thread, or a program that the session needs.
pub(crate) fn is_needed(pid: u32) -> bool {
    /// `PF_KTHREAD` of the kernel.
    const KERNEL_THREAD: u32 = 0x0020_0000;
    let flags = stat(pid)
        .and_then(|stat| stat.split_ascii_whitespace().nth(6)?.parse::<u32>().ok())
        .unwrap_or(0);
    let name = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    flags & KERNEL_THREAD != 0 || crate::programs::is_needed(name.trim_end())
}

pub(crate) fn ask_politely(_: u32) -> bool {
    false
}

/// The fields after the name, which can contain spaces and brackets itself.
fn stat(pid: u32) -> Option<String> {
    let bytes = fs::read(format!("/proc/{pid}/stat")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(text.rsplit_once(')')?.1.to_owned())
}
