//! TCache - GPUI dashboard for the dm-cache volumes on this machine.
//!
//! The GUI itself runs unprivileged. Every 2 s it asks the root helper
//! (`sudo -n /usr/local/libexec/tcache-helper status`) for a JSON snapshot of
//! both caches and renders it; mode switches and flushes go through the same helper.

use gpui::{
    App, AppContext, Bounds, ClickEvent, ClipboardItem, Context, FontWeight, IntoElement, KeyBinding,
    ParentElement, QuitMode, Render, SharedString, StatefulInteractiveElement, Styled, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, rgba,
    size,
};
use gpui_platform::application;
use tcache::bench::{self, PhaseResult};
use tcache::model::{ActionResult, CheckReport, DiskChoices, DiskReport, SetupCandidates, Status, VolumeStatus};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

actions!(cache_ui, [Refresh, ToggleSidebar, GoDashboard, GoDisks, GoActivity, GoGuideSetup, GoGuideControl, GoGuideRecovery, GoHealth, GoSettings, CloseOverlay, FocusNext, FocusPrev]);

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

// ---------------------------------------------------------------- palette & theme

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum ThemeMode {
    System,
    Light,
    Dark,
}
impl Default for ThemeMode {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum AccentChoice {
    Amber,
    Teal,
    Blue,
    Violet,
    Green,
}
impl Default for AccentChoice {
    fn default() -> Self {
        Self::Amber
    }
}
impl AccentChoice {
    const ALL: [AccentChoice; 5] = [Self::Amber, Self::Teal, Self::Blue, Self::Violet, Self::Green];
    fn label(self) -> &'static str {
        match self {
            Self::Amber => "Amber",
            Self::Teal => "Teal",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Green => "Green",
        }
    }
    /// (accent, hover, pressed, text on accent) for the dark theme.
    fn dark(self) -> (u32, u32, u32, u32) {
        match self {
            Self::Amber => (0xf3a64b, 0xf7b55e, 0xd98f35, 0x1b1408),
            Self::Teal => (0x3fc9ba, 0x5fd6c8, 0x2ea99b, 0x10141a),
            Self::Blue => (0x8ea6ff, 0xa6b9ff, 0x6f8cf0, 0x10141a),
            Self::Violet => (0xd692e8, 0xe2aaf0, 0xbb72d4, 0x10141a),
            Self::Green => (0x4cc38a, 0x66d39c, 0x36a874, 0x10141a),
        }
    }
    /// (accent, hover, pressed) for the light theme; text on accent is white.
    fn light(self) -> (u32, u32, u32) {
        match self {
            Self::Amber => (0xb86a12, 0xc97a1f, 0xa25c0c),
            Self::Teal => (0x0f8a80, 0x13998e, 0x0c766e),
            Self::Blue => (0x3f5ee8, 0x5170f2, 0x334fcc),
            Self::Violet => (0x9244c7, 0xa256d4, 0x7c37ad),
            Self::Green => (0x1c8f4d, 0x22a05a, 0x177b41),
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    is_light: bool,
    bg: u32,
    surface: u32,
    surface_2: u32,
    inset: u32,
    border: u32,
    border_soft: u32,
    track: u32,
    text: u32,
    text_2: u32,
    text_3: u32,
    hover_bg: u32,
    hover_border: u32,
    press_bg: u32,
    chip_bg: u32,
    overlay: u32,
    accent: u32,
    accent_soft: u32,
    accent_deep: u32,
    accent_fg: u32,
    accent_tint: u32,
    accent_border: u32,
    accent_tint_hover: u32,
    accent_text: u32,
    teal: u32,
    teal_tint: u32,
    teal_border: u32,
    green: u32,
    green_tint: u32,
    green_border: u32,
    green_text: u32,
    on_solid: u32,
    red: u32,
    red_tint: u32,
    red_border: u32,
    red_text: u32,
    knob_on: u32,
    knob_off: u32,
    logo_fg: u32,
    btn_tint_bg: u32,
    btn_tint_hover: u32,
    solid_edge: u32,
    accents: [u32; 5],
}

fn rgb_mix(a: u32, b: u32, t: f32) -> u32 {
    let mix = |s: u32| {
        let x = ((a >> s) & 0xff) as f32;
        let y = ((b >> s) & 0xff) as f32;
        (x + (y - x) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

impl Palette {
    fn dark(choice: AccentChoice) -> Self {
        let (accent, accent_soft, accent_deep, accent_fg) = choice.dark();
        let base = 0x0b0d14;
        Self {
            is_light: false,
            bg: base,
            surface: 0x11141c,
            surface_2: 0x1a1e28,
            inset: 0x0c0f16,
            border: 0x262b36,
            border_soft: 0x1d212a,
            track: 0x1e222c,
            text: 0xeef0f5,
            text_2: 0xa3a9b8,
            text_3: 0x7a8296,
            hover_bg: 0x212631,
            hover_border: 0x333a46,
            press_bg: 0x171b24,
            chip_bg: 0x1a222c,
            overlay: 0x04060ae6,
            accent,
            accent_soft,
            accent_deep,
            accent_fg,
            accent_tint: rgb_mix(accent, base, 0.85),
            accent_border: rgb_mix(accent, base, 0.68),
            accent_tint_hover: rgb_mix(accent, base, 0.80),
            accent_text: rgb_mix(accent, 0xffffff, 0.45),
            teal: 0x3fc9ba,
            teal_tint: 0x0f2a27,
            teal_border: 0x1f4a45,
            green: 0x4cc38a,
            green_tint: 0x10261f,
            green_border: 0x24503f,
            green_text: 0xd2f3e4,
            on_solid: 0x0c1014,
            red: 0xe5484d,
            red_tint: 0x2a1618,
            red_border: 0x5c2c33,
            red_text: 0xffd6d9,
            knob_on: 0x10141a,
            knob_off: 0x8b98aa,
            logo_fg: 0x1a1206,
            btn_tint_bg: 0xffffff12,
            btn_tint_hover: 0xffffff20,
            solid_edge: 0xffffff1f,
            accents: [accent, 0x3fc9ba, 0x8ea6ff, 0xd692e8, 0x7bd88f],
        }
    }

    fn light(choice: AccentChoice) -> Self {
        let (accent, accent_soft, accent_deep) = choice.light();
        let white = 0xffffff;
        let (teal, green, red) = (0x0f8a80, 0x1c8f4d, 0xc9343a);
        Self {
            is_light: true,
            bg: 0xf3f5f8,
            surface: 0xffffff,
            surface_2: 0xe9ecf2,
            inset: 0xeef0f5,
            border: 0xd2d7e0,
            border_soft: 0xe2e6ed,
            track: 0xdde1e9,
            text: 0x141821,
            text_2: 0x475062,
            text_3: 0x646d80,
            hover_bg: 0xe3e7ee,
            hover_border: 0xc3c9d6,
            press_bg: 0xd8dde6,
            chip_bg: 0xeceef3,
            overlay: 0x10141f80,
            accent,
            accent_soft,
            accent_deep,
            accent_fg: white,
            accent_tint: rgb_mix(accent, white, 0.87),
            accent_border: rgb_mix(accent, white, 0.55),
            accent_tint_hover: rgb_mix(accent, white, 0.82),
            accent_text: rgb_mix(accent, 0x000000, 0.25),
            teal,
            teal_tint: rgb_mix(teal, white, 0.88),
            teal_border: rgb_mix(teal, white, 0.55),
            green,
            green_tint: rgb_mix(green, white, 0.88),
            green_border: rgb_mix(green, white, 0.55),
            green_text: rgb_mix(green, 0x000000, 0.55),
            on_solid: white,
            red,
            red_tint: rgb_mix(red, white, 0.88),
            red_border: rgb_mix(red, white, 0.55),
            red_text: rgb_mix(red, 0x000000, 0.25),
            knob_on: white,
            knob_off: white,
            logo_fg: white,
            btn_tint_bg: 0x0000000f,
            btn_tint_hover: 0x0000001c,
            solid_edge: 0xffffff3d,
            accents: [accent, teal, 0x3f5ee8, 0x9244c7, green],
        }
    }
}

thread_local! {
    static PALETTE: std::cell::Cell<Palette> = std::cell::Cell::new(Palette::dark(AccentChoice::Amber));
}

fn pal() -> Palette {
    PALETTE.with(|c| c.get())
}

/// Resolve the configured theme (following the desktop when asked) and publish it.
fn apply_theme(settings: &Settings) {
    let use_light = match settings.theme {
        ThemeMode::Light => true,
        ThemeMode::Dark => false,
        ThemeMode::System => !system_prefers_dark(),
    };
    let p = if use_light { Palette::light(settings.accent) } else { Palette::dark(settings.accent) };
    PALETTE.with(|c| c.set(p));
}

/// `true` = dark, `false` = light, `None` = no preference reported.
fn parse_gsettings_scheme(out: &str) -> Option<bool> {
    if out.contains("prefer-dark") {
        Some(true)
    } else if out.contains("prefer-light") || out.contains("'default'") {
        Some(false)
    } else {
        None
    }
}

/// XDG portal `color-scheme` read result: uint32 1 = dark, 2 = light.
fn parse_portal_scheme(out: &str) -> Option<bool> {
    if out.contains("uint32 1") {
        Some(true)
    } else if out.contains("uint32 2") {
        Some(false)
    } else {
        None
    }
}

/// Desktop colour preference from the GNOME/GTK setting, then the XDG portal; dark if unknown.
fn system_prefers_dark() -> bool {
    if let Ok(out) = Command::new("gsettings").args(["get", "org.gnome.desktop.interface", "color-scheme"]).output() {
        if out.status.success() {
            if let Some(dark) = parse_gsettings_scheme(&String::from_utf8_lossy(&out.stdout)) {
                return dark;
            }
        }
    }
    if let Ok(out) = Command::new("gdbus").args([
        "call",
        "--session",
        "--dest",
        "org.freedesktop.portal.Desktop",
        "--object-path",
        "/org/freedesktop/portal/desktop",
        "--method",
        "org.freedesktop.portal.Settings.Read",
        "org.freedesktop.appearance",
        "color-scheme",
    ])
    .output()
    {
        if out.status.success() {
            if let Some(dark) = parse_portal_scheme(&String::from_utf8_lossy(&out.stdout)) {
                return dark;
            }
        }
    }
    true
}

fn accent_for(idx: usize) -> u32 {
    let a = pal().accents;
    a[idx % a.len()]
}

const MONO: &str = "JetBrainsMono Nerd Font";
const UI: &str = "Noto Sans";

// ---------------------------------------------------------------- icons (Lucide-style, 24x24, stroke = current text colour)

const ICON_HISTORY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/></svg>"#;
const ICON_HEART_PULSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/><path d="M3.22 12H9.5l.5-1 2 4.5 2-7 1.5 3.5h5.27"/></svg>"#;
const ICON_PANEL_CLOSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/><path d="m16 15-3-3 3-3"/></svg>"#;
const ICON_PANEL_OPEN: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="18" x="3" y="3" rx="2"/><path d="M9 3v18"/><path d="m14 9 3 3-3 3"/></svg>"#;
const ICON_GAUGE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m12 14 4-4"/><path d="M3.34 19a10 10 0 1 1 17.32 0"/></svg>"#;
const ICON_DOWNLOAD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17V3"/><path d="m6 11 6 6 6-6"/><path d="M19 21H5"/></svg>"#;
const ICON_REFRESH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/></svg>"#;
const ICON_PLAY: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><polygon points="6 3 20 12 6 21 6 3"/></svg>"#;
const ICON_POWER: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.77.04"/></svg>"#;
const ICON_ZAP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 14a1 1 0 0 1-.78-1.63l9.9-10.2a.5.5 0 0 1 .86.46l-1.92 6.02A1 1 0 0 0 13 10h7a1 1 0 0 1 .78 1.63l-9.9 10.2a.5.5 0 0 1-.86-.46l1.92-6.02A1 1 0 0 0 11 14z"/></svg>"#;
const ICON_PLUS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>"#;
const ICON_SLIDERS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/></svg>"#;
const ICON_LIST_CHECKS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="m3 17 2 2 4-4"/><path d="m3 7 2 2 4-4"/><path d="M13 6h8"/><path d="M13 12h8"/><path d="M13 18h8"/></svg>"#;
const ICON_HDD: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><line x1="22" x2="2" y1="12" y2="12"/><path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><line x1="6" x2="6.01" y1="16" y2="16"/><line x1="10" x2="10.01" y1="16" y2="16"/></svg>"#;
const ICON_HELP: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><path d="M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"/><path d="M12 17h.01"/></svg>"#;

fn icon(data: &'static [u8], size: f32, color: u32) -> impl IntoElement {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(gpui::svg().size(px(size)).flex_none().data(data).text_color(rgb(color)))
}

fn button_content(label: &'static str, icon_data: Option<&'static [u8]>, icon_size: f32, icon_color: u32) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .when(icon_data.is_some(), |d| d.child(icon(icon_data.unwrap(), icon_size, icon_color)))
        .child(label)
}

// ---------------------------------------------------------------- helper bridge

const HELPER: &str = "/usr/local/libexec/tcache-helper";
const LEGACY_HELPER: &str = "/usr/local/libexec/optane-cache-helper";

/// Use the new helper path once installed; fall back to the old one before ./install.sh runs.
fn active_helper() -> &'static str {
    if std::path::Path::new(HELPER).exists() { HELPER } else { LEGACY_HELPER }
}

fn run_helper(args: &[&str]) -> Result<String, String> {
    let out = Command::new("sudo")
        .arg("-n")
        .arg(active_helper())
        .args(args)
        .output()
        .map_err(|e| format!("cannot run sudo: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { format!("helper exited with {}", out.status) } else { err })
    }
}

fn fetch_status() -> Result<Status, String> {
    let out = run_helper(&["status"])?;
    serde_json::from_str::<Status>(&out).map_err(|e| format!("bad status JSON from helper: {e}"))
}

fn run_action(args: &[&str]) -> ActionResult {
    match run_helper(args).and_then(|o| {
        serde_json::from_str::<ActionResult>(&o).map_err(|e| format!("bad action JSON from helper: {e}"))
    }) {
        Ok(a) => a,
        Err(message) => ActionResult { ok: false, message },
    }
}

// ---------------------------------------------------------------- formatting

fn fmt_compact(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn fmt_bytes(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let v = bytes as f64;
    if v >= K.powi(4) {
        format!("{:.2} TiB", v / K.powi(4))
    } else if v >= K.powi(3) {
        let g = v / K.powi(3);
        if g >= 100.0 { format!("{g:.0} GiB") } else { format!("{g:.2} GiB") }
    } else if v >= K.powi(2) {
        format!("{:.1} MiB", v / K.powi(2))
    } else if v >= K {
        format!("{:.0} KiB", v / K)
    } else {
        format!("{bytes} B")
    }
}

/// Just the GiB number (no unit) for the "0.53 / 13.04 GiB" cache-usage tile.
fn fmt_mb(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 10.0 { format!("{mb:.0} MiB") } else { format!("{mb:.1} MiB") }
}

fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn local_hms(epoch: u64) -> String {
    let t = epoch as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
}

fn util_pct(used: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { (used as f64 / total as f64 * 100.0).clamp(0.0, 100.0) }
}

// ---------------------------------------------------------------- state

#[derive(Clone, Copy)]
struct Counters {
    read_hits: u64,
    read_misses: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Ok,
    Err,
}

struct Toast {
    id: u64,
    kind: ToastKind,
    text: SharedString,
}

#[derive(Clone)]
struct LogEntry {
    time: String,
    kind: ToastKind,
    text: SharedString,
}

const HISTORY_LEN: usize = 48;

// ---------------------------------------------------------------- user settings

#[derive(Clone, Serialize, Deserialize)]
struct Settings {
    /// Auto-refresh interval in seconds: 1, 2, 5 or 10.
    poll_secs: u64,
    /// Pre-selected benchmark pass length in seconds: 3, 5 or 10.
    bench_secs: u64,
    /// Ask before switching a volume from write-through to write-back.
    confirm_writeback: bool,
    /// Ask before deactivating a cache volume.
    confirm_deactivate: bool,
    /// Colour theme: follow the desktop, light or dark.
    #[serde(default)]
    theme: ThemeMode,
    /// Accent colour used for buttons, highlights and charts.
    #[serde(default)]
    accent: AccentChoice,
    /// Sidebar collapsed to the icon-only rail.
    #[serde(default)]
    sidebar_compact: bool,
    /// Last page shown, restored on the next start.
    #[serde(default = "default_last_page")]
    last_page: String,
    /// Last window size (logical pixels), clamped to the minimum on start.
    #[serde(default = "default_window_w")]
    window_w: u32,
    #[serde(default = "default_window_h")]
    window_h: u32,
    /// Custom key bindings: action key -> keystroke (missing = default).
    #[serde(default)]
    shortcuts: std::collections::BTreeMap<String, String>,
}

fn default_last_page() -> String {
    "dashboard".to_string()
}
fn default_window_w() -> u32 {
    1220
}
fn default_window_h() -> u32 {
    850
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            poll_secs: 2,
            bench_secs: 5,
            confirm_writeback: true,
            confirm_deactivate: true,
            theme: ThemeMode::System,
            accent: AccentChoice::Amber,
            sidebar_compact: false,
            last_page: default_last_page(),
            window_w: default_window_w(),
            window_h: default_window_h(),
            shortcuts: std::collections::BTreeMap::new(),
        }
    }
}

fn config_base() -> std::path::PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
}

fn settings_path() -> std::path::PathBuf {
    config_base().join("tcache").join("settings.json")
}

fn legacy_settings_path() -> std::path::PathBuf {
    config_base().join("optane-cache").join("settings.json")
}

fn load_settings() -> Settings {
    let path = if settings_path().exists() { settings_path() } else { legacy_settings_path() };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    let mut s: Settings = serde_json::from_str(&text).unwrap_or_default();
    if !matches!(s.poll_secs, 1 | 2 | 5 | 10) {
        s.poll_secs = 2;
    }
    if !matches!(s.bench_secs, 3 | 5 | 10) {
        s.bench_secs = 5;
    }
    s
}

fn save_settings(s: &Settings) -> Result<(), String> {
    let path = settings_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

// ---------------------------------------------------------------- benchmark state

const BENCH_STEPS: [&str; 5] = [
    "Prepare 512 MiB test file",
    "Sequential read",
    "Random 4 KiB read",
    "Sequential write",
    "Remove test file",
];
const BENCH_DONE: usize = 5;
const BENCH_HISTORY_MAX: usize = 5;

#[derive(Clone)]
struct BenchPhaseView {
    title: &'static str,
    main: String,
    detail: String,
    /// (hit percent, hits, misses)
    cache: Option<(f64, u64, u64)>,
}

#[derive(Clone)]
struct BenchRunView {
    step: usize,
    phases: Vec<BenchPhaseView>,
}

struct BenchHistoryEntry {
    when: String,
    duration_s: u64,
    phases: Vec<BenchPhaseView>,
}

#[derive(Clone, Serialize, Deserialize)]
struct BenchRecord {
    volume: String,
    at: String,
    mode: String,
    duration_s: u64,
    seq_read_mbs: f64,
    rand_read_iops: f64,
    seq_write_mbs: f64,
}

fn bench_records_path() -> std::path::PathBuf {
    settings_path().with_file_name("benchmarks.json")
}

fn legacy_bench_records_path() -> std::path::PathBuf {
    legacy_settings_path().with_file_name("benchmarks.json")
}

fn load_bench_records() -> Vec<BenchRecord> {
    let path = if bench_records_path().exists() { bench_records_path() } else { legacy_bench_records_path() };
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<BenchRecord>>(&t).ok())
        .unwrap_or_default()
}

fn save_bench_records(records: &[BenchRecord]) -> Result<(), String> {
    let path = bench_records_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let json = serde_json::to_string_pretty(records).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn parse_leading_num(s: &str) -> f64 {
    let cleaned: String = s
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
        .filter(|c| *c != ',')
        .collect();
    cleaned.parse().unwrap_or(0.0)
}

fn container_hint(message: &str) -> Option<String> {
    if message.contains("Docker container") || message.contains("Podman container") {
        Some(message.to_string())
    } else {
        None
    }
}

fn smart_diffs(prev: [u64; 4], cur: [u64; 4]) -> Vec<String> {
    const NAMES: [&str; 4] = ["reallocated", "pending", "uncorrectable", "media errors"];
    (0..4)
        .filter(|&i| cur[i] > prev[i])
        .map(|i| format!("{} {} \u{2192} {}", NAMES[i], prev[i], cur[i]))
        .collect()
}

struct ShortcutDef {
    key: &'static str,
    label: &'static str,
    default: &'static str,
}

const SHORTCUTS: [ShortcutDef; 11] = [
    ShortcutDef { key: "refresh", label: "Refresh the current page", default: "r" },
    ShortcutDef { key: "toggle_sidebar", label: "Collapse or expand the sidebar", default: "ctrl-b" },
    ShortcutDef { key: "go_dashboard", label: "Go to Dashboard", default: "ctrl-1" },
    ShortcutDef { key: "go_disks", label: "Go to Disks", default: "ctrl-2" },
    ShortcutDef { key: "go_activity", label: "Go to Activity", default: "ctrl-3" },
    ShortcutDef { key: "go_guide_setup", label: "Go to First setup (guide)", default: "ctrl-4" },
    ShortcutDef { key: "go_guide_control", label: "Go to Activate & deactivate (guide)", default: "ctrl-5" },
    ShortcutDef { key: "go_guide_recovery", label: "Go to Recovery & tips", default: "ctrl-6" },
    ShortcutDef { key: "go_health", label: "Go to Health", default: "ctrl-7" },
    ShortcutDef { key: "go_settings", label: "Go to Settings", default: "ctrl-8" },
    ShortcutDef { key: "close_overlay", label: "Close the open dialog", default: "escape" },
];

fn shortcut_default(key: &str) -> &'static str {
    SHORTCUTS.iter().find(|d| d.key == key).map(|d| d.default).unwrap_or("")
}

fn pretty_shortcut(stroke: &str) -> String {
    let parts: Vec<&str> = stroke.split('-').collect();
    let mut out: Vec<String> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        let s = if last {
            match *part {
                "escape" => "Esc".to_string(),
                "space" => "Space".to_string(),
                "return" | "enter" => "Enter".to_string(),
                "tab" => "Tab".to_string(),
                "backspace" => "Backspace".to_string(),
                "delete" => "Delete".to_string(),
                "up" | "down" | "left" | "right" => {
                    let mut c = part.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                }
                other => other.to_uppercase(),
            }
        } else {
            match *part {
                "ctrl" | "control" => "Ctrl".to_string(),
                "shift" => "Shift".to_string(),
                "alt" | "option" => "Alt".to_string(),
                "super" | "meta" | "cmd" | "platform" => "Super".to_string(),
                other => other.to_string(),
            }
        };
        out.push(s);
    }
    out.join("+")
}

fn shortcut_action(key: &'static str) -> Box<dyn gpui::Action> {
    match key {
        "refresh" => Box::new(Refresh),
        "toggle_sidebar" => Box::new(ToggleSidebar),
        "go_dashboard" => Box::new(GoDashboard),
        "go_disks" => Box::new(GoDisks),
        "go_activity" => Box::new(GoActivity),
        "go_guide_setup" => Box::new(GoGuideSetup),
        "go_guide_control" => Box::new(GoGuideControl),
        "go_guide_recovery" => Box::new(GoGuideRecovery),
        "go_health" => Box::new(GoHealth),
        "go_settings" => Box::new(GoSettings),
        _ => Box::new(CloseOverlay),
    }
}

fn shortcut_bindings(cx: &App, shortcuts: &std::collections::BTreeMap<String, String>) -> Vec<KeyBinding> {
    let mut out: Vec<KeyBinding> = Vec::new();
    let mut push = |stroke: &str, action: Box<dyn gpui::Action>, fallback: Option<&str>| {
        let mut b = KeyBinding::load(stroke, action, None, false, None, cx);
        if b.is_err() {
            if let Some(fb) = fallback {
                let def = SHORTCUTS.iter().find(|d| d.default == fb).map(|d| d.key).unwrap_or("refresh");
                b = KeyBinding::load(fb, shortcut_action(def), None, false, None, cx);
            }
        }
        if let Ok(b) = b {
            out.push(b);
        }
    };
    push("tab", Box::new(FocusNext), None);
    push("shift-tab", Box::new(FocusPrev), None);
    for def in SHORTCUTS {
        let stroke = shortcuts.get(def.key).map(|s| s.as_str()).unwrap_or(def.default);
        // invalid saved stroke falls back to the default (the default is always parseable)
        let mut b = KeyBinding::load(stroke, shortcut_action(def.key), None, false, None, cx);
        if b.is_err() {
            b = KeyBinding::load(def.default, shortcut_action(def.key), None, false, None, cx);
        }
        if let Ok(b) = b {
            out.push(b);
        }
    }
    out
}

fn apply_shortcut_bindings(cx: &mut App, shortcuts: &std::collections::BTreeMap<String, String>) {
    cx.clear_key_bindings();
    cx.bind_keys(shortcut_bindings(cx, shortcuts));
}

fn local_datetime(epoch: u64) -> String {
    let t = epoch as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min)
}

struct BenchUi {
    volume_idx: usize,
    duration_s: u64,
    run: Option<BenchRunView>,
    error: Option<String>,
}

#[derive(Clone, Copy)]
struct BenchCounters {
    read_hits: u64,
    read_misses: u64,
    write_hits: u64,
    write_misses: u64,
}

fn now_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn fetch_volume_counters(vol_id: &str) -> Option<BenchCounters> {
    let status = fetch_status().ok()?;
    let v = status.volumes.into_iter().find(|v| v.id == vol_id)?;
    Some(BenchCounters {
        read_hits: v.read_hits,
        read_misses: v.read_misses,
        write_hits: v.write_hits,
        write_misses: v.write_misses,
    })
}

fn read_cache_delta(before: Option<&BenchCounters>, after: Option<&BenchCounters>) -> Option<(f64, u64, u64)> {
    let (b, a) = (before?, after?);
    let hits = a.read_hits.saturating_sub(b.read_hits);
    let misses = a.read_misses.saturating_sub(b.read_misses);
    let total = hits + misses;
    if total == 0 { None } else { Some((hits as f64 / total as f64 * 100.0, hits, misses)) }
}

fn write_cache_delta(before: Option<&BenchCounters>, after: Option<&BenchCounters>) -> Option<(f64, u64, u64)> {
    let (b, a) = (before?, after?);
    let hits = a.write_hits.saturating_sub(b.write_hits);
    let misses = a.write_misses.saturating_sub(b.write_misses);
    let total = hits + misses;
    if total == 0 { None } else { Some((hits as f64 / total as f64 * 100.0, hits, misses)) }
}

fn bench_view_seq_read(r: &PhaseResult, cache: Option<(f64, u64, u64)>) -> BenchPhaseView {
    BenchPhaseView {
        title: "Sequential read",
        main: format!("{:.1} MB/s", r.mb_per_s()),
        detail: format!("{} read in {:.1} s", fmt_bytes(r.bytes), r.elapsed.as_secs_f64()),
        cache,
    }
}

fn bench_view_rand_read(r: &PhaseResult, cache: Option<(f64, u64, u64)>) -> BenchPhaseView {
    BenchPhaseView {
        title: "Random 4 KiB read",
        main: format!("{} IOPS", fmt_num(r.ops)),
        detail: format!("{:.1} MB/s \u{00b7} {:.2} ms avg \u{00b7} QD1", r.mb_per_s(), r.avg_ms()),
        cache,
    }
}

fn bench_view_seq_write(r: &PhaseResult, cache: Option<(f64, u64, u64)>) -> BenchPhaseView {
    BenchPhaseView {
        title: "Sequential write",
        main: format!("{:.1} MB/s", r.mb_per_s()),
        detail: format!("{} written in {:.1} s \u{00b7} fsync after timing", fmt_bytes(r.bytes), r.elapsed.as_secs_f64()),
        cache,
    }
}

fn short_bench_title(title: &str) -> &'static str {
    match title {
        "Sequential read" => "Seq read",
        "Random 4 KiB read" => "4K random",
        "Sequential write" => "Seq write",
        _ => "Test",
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum GuideTab {
    Setup,
    Control,
    Recovery,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Dashboard,
    Disks,
    Activity,
    Guide(GuideTab),
    Health,
    Settings,
}

fn page_key(page: Page) -> &'static str {
    match page {
        Page::Dashboard => "dashboard",
        Page::Disks => "disks",
        Page::Activity => "activity",
        Page::Guide(GuideTab::Setup) => "guide-first-setup",
        Page::Guide(GuideTab::Control) => "guide-control",
        Page::Guide(GuideTab::Recovery) => "guide-recovery",
        Page::Health => "health",
        Page::Settings => "settings",
    }
}

fn page_from_key(key: &str) -> Page {
    match key {
        "disks" => Page::Disks,
        "activity" => Page::Activity,
        "guide-first-setup" => Page::Guide(GuideTab::Setup),
        "guide-control" => Page::Guide(GuideTab::Control),
        "guide-recovery" => Page::Guide(GuideTab::Recovery),
        "health" => Page::Health,
        "settings" => Page::Settings,
        _ => Page::Dashboard,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum StopAction {
    Activate,
    Deactivate,
    Unmount,
}

#[derive(Clone, Copy, PartialEq)]
enum SetupStep {
    Welcome,
    CacheDisk,
    Targets,
    Finish,
}

struct SetupWizardUi {
    step: SetupStep,
    candidates: Option<SetupCandidates>,
    loading: bool,
    load_error: Option<String>,
    cache_dev: Option<String>,
    targets: Vec<String>,
    /// Cache share per selected target in MiB, same order as `targets`.
    sizes_mib: Vec<u64>,
    busy: bool,
    action_error: Option<String>,
    result: Option<String>,
}

fn fresh_wizard() -> SetupWizardUi {
    SetupWizardUi {
        step: SetupStep::Welcome,
        candidates: None,
        loading: false,
        load_error: None,
        cache_dev: None,
        targets: Vec::new(),
        sizes_mib: Vec::new(),
        busy: false,
        action_error: None,
        result: None,
    }
}

struct AddDiskUi {
    choices: Option<DiskChoices>,
    loading: bool,
    error: Option<String>,
    selected: Option<String>,
    busy: bool,
    action_error: Option<String>,
}

struct CacheApp {
    status: Option<Status>,
    error: Option<String>,
    refreshed_at: Option<String>,
    history: Vec<VecDeque<f32>>,
    prev: Vec<Option<Counters>>,
    busy: Vec<Option<SharedString>>,
    confirm_writeback: Option<usize>,
    toast: Option<Toast>,
    toast_seq: u64,
    log: VecDeque<LogEntry>,
    busy_dirty_start: Vec<Option<u64>>,
    bench: Option<BenchUi>,
    bench_cancel: Arc<AtomicBool>,
    bench_history: Vec<Vec<BenchHistoryEntry>>,
    deactivate_confirm: Option<usize>,
    remove_confirm: Option<usize>,
    stop_confirm: Option<(usize, StopAction)>,
    activate_hint: Vec<Option<String>>,
    deactivate_hint: Vec<Option<String>>,
    unmount_hint: Option<String>,
    smart_seen: std::collections::HashMap<String, [u64; 4]>,
    capture_shortcut: Option<&'static str>,
    key_interceptor: Option<gpui::Subscription>,
    page: Page,
    sidebar_collapsed: bool,
    disks: Option<DiskReport>,
    disks_error: Option<String>,
    disks_loading: bool,
    disks_fetched: Option<std::time::Instant>,
    mount_busy: Option<String>,
    details_open: Vec<bool>,
    check: Option<CheckReport>,
    check_error: Option<String>,
    check_loading: bool,
    check_fetched: Option<std::time::Instant>,
    system_dark: Option<bool>,
    system_checked: Option<std::time::Instant>,
    bench_records: Vec<BenchRecord>,
    smart_starting: Option<String>,
    last_size_save: Option<std::time::Instant>,
    add_disk: Option<AddDiskUi>,
    wizard: Option<SetupWizardUi>,
    wizard_seen: bool,
    settings: Settings,
    settings_error: Option<String>,
    poll_ms: Arc<AtomicU64>,
    _task: Task<()>,
}

impl CacheApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let volume_count = 2;
        let settings = load_settings();
        apply_theme(&settings);
        init_focus_map(cx);
        let start_page = page_from_key(&settings.last_page);
        let start_compact = settings.sidebar_compact;
        let poll_ms = Arc::new(AtomicU64::new(settings.poll_secs * 1000));
        let poll_ms_task = poll_ms.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                let res = cx.background_executor().spawn(async { fetch_status() }).await;
                let alive = this
                    .update(cx, |app, cx| {
                        app.apply(res);
                        app.maybe_auto_wizard(cx);
                        app.maybe_fetch_disks(cx);
                        app.maybe_fetch_check(cx);
                        app.watch_system_theme(cx);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    return;
                }
                let ms = poll_ms_task.load(Ordering::Relaxed).max(500);
                cx.background_executor().timer(Duration::from_millis(ms)).await;
            }
        });
        Self {
            status: None,
            error: None,
            refreshed_at: None,
            history: (0..volume_count).map(|_| VecDeque::with_capacity(HISTORY_LEN)).collect(),
            prev: (0..volume_count).map(|_| None).collect(),
            busy: (0..volume_count).map(|_| None).collect(),
            confirm_writeback: None,
            toast: None,
            toast_seq: 0,
            log: VecDeque::new(),
            busy_dirty_start: (0..volume_count).map(|_| None).collect(),
            bench: None,
            bench_cancel: Arc::new(AtomicBool::new(false)),
            bench_history: (0..volume_count).map(|_| Vec::new()).collect(),
            deactivate_confirm: None,
            remove_confirm: None,
            stop_confirm: None,
            activate_hint: (0..volume_count).map(|_| None).collect(),
            deactivate_hint: (0..volume_count).map(|_| None).collect(),
            unmount_hint: None,
            smart_seen: std::collections::HashMap::new(),
            capture_shortcut: None,
            key_interceptor: None,
            page: start_page,
            sidebar_collapsed: start_compact,
            disks: None,
            disks_error: None,
            disks_loading: false,
            disks_fetched: None,
            mount_busy: None,
            details_open: (0..volume_count).map(|_| false).collect(),
            check: None,
            check_error: None,
            check_loading: false,
            check_fetched: None,
            system_dark: None,
            system_checked: None,
            bench_records: load_bench_records(),
            smart_starting: None,
            last_size_save: None,
            add_disk: None,
            wizard: None,
            wizard_seen: false,
            settings,
            settings_error: None,
            poll_ms,
            _task: task,
        }
    }

    fn apply(&mut self, res: Result<Status, String>) {
        match res {
            Ok(status) => {
                let n_vols = status.volumes.len();
                while self.history.len() < n_vols {
                    self.history.push(VecDeque::with_capacity(HISTORY_LEN));
                    self.prev.push(None);
                    self.busy.push(None);
                    self.busy_dirty_start.push(None);
                    self.activate_hint.push(None);
                    self.deactivate_hint.push(None);
                    self.bench_history.push(Vec::new());
                    self.details_open.push(false);
                }
                for (i, vol) in status.volumes.iter().enumerate().take(self.history.len()) {
                    let cur = Counters {
                        read_hits: vol.read_hits,
                        read_misses: vol.read_misses,
                    };
                    match self.prev[i] {
                        Some(prev) if vol.assembled && cur.read_hits >= prev.read_hits && cur.read_misses >= prev.read_misses => {
                            let d_hits = cur.read_hits - prev.read_hits;
                            let d_misses = cur.read_misses - prev.read_misses;
                            let total = d_hits + d_misses;
                            let pct = if total > 0 {
                                d_hits as f32 / total as f32 * 100.0
                            } else if let Some(last) = self.history[i].back() {
                                *last
                            } else {
                                util_pct(cur.read_hits, cur.read_hits + cur.read_misses) as f32
                            };
                            self.push_sample(i, pct);
                            self.prev[i] = Some(cur);
                        }
                        Some(_) if vol.assembled => {
                            // counters restarted (device recreated)
                            self.prev[i] = Some(cur);
                        }
                        Some(_) => {}
                        None if vol.assembled => {
                            let pct = util_pct(cur.read_hits, cur.read_hits + cur.read_misses) as f32;
                            self.push_sample(i, pct);
                            self.prev[i] = Some(cur);
                        }
                        None => {}
                    }
                }
                self.refreshed_at = Some(local_hms(status.timestamp));
                self.status = Some(status);
                self.error = None;
                if self.confirm_writeback.is_some() {
                    self.confirm_writeback = None;
                }
            }
            Err(e) => {
                self.error = Some(e);
            }
        }
    }

    fn push_sample(&mut self, i: usize, pct: f32) {
        let buf = &mut self.history[i];
        if buf.len() == HISTORY_LEN {
            buf.pop_front();
        }
        buf.push_back(pct.clamp(0.0, 100.0));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Disks {
            self.fetch_disks(cx);
        } else if self.page == Page::Health {
            self.fetch_check(cx);
        } else {
            self.maybe_fetch_disks(cx);
        }
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async { fetch_status() }).await;
            let _ = this.update(cx, |app, cx| {
                app.apply(res);
                cx.notify();
            });
        })
        .detach();
    }

    fn push_log(&mut self, text: impl Into<SharedString>, kind: ToastKind) {
        self.log.push_front(LogEntry { time: local_hms(now_epoch()), kind, text: text.into() });
        while self.log.len() > 30 {
            self.log.pop_back();
        }
    }

    fn show_toast(&mut self, text: impl Into<SharedString>, kind: ToastKind, cx: &mut Context<Self>) {
        let text: SharedString = text.into();
        self.push_log(text.clone(), kind);
        self.toast_seq += 1;
        let id = self.toast_seq;
        self.toast = Some(Toast { id, kind, text });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(7)).await;
            let _ = this.update(cx, |app, cx| {
                if app.toast.as_ref().is_some_and(|t| t.id == id) {
                    app.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn request_mode(&mut self, idx: usize, mode: &'static str, cx: &mut Context<Self>) {
        if self.busy.get(idx).is_none_or(|b| b.is_some()) {
            return;
        }
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return;
        };
        if !vol.assembled || vol.mode == mode {
            self.confirm_writeback = None;
            cx.notify();
            return;
        }
        // Turning write-back on puts unwritten data at risk; ask for one inline confirmation.
        if mode == "writeback" && self.settings.confirm_writeback && self.confirm_writeback != Some(idx) {
            self.confirm_writeback = Some(idx);
            cx.notify();
            return;
        }
        self.confirm_writeback = None;
        let vol_id = vol.id.clone();
        let label = if mode == "writeback" { "Switching to write-back\u{2026}" } else { "Switching to write-through\u{2026}" };
        self.busy[idx] = Some(SharedString::from(label));
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { run_action(&["set-mode", &vol_id, mode]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn request_flush(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.busy.get(idx).is_none_or(|b| b.is_some()) {
            return;
        }
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return;
        };
        if !vol.assembled || vol.dirty_blocks == 0 {
            return;
        }
        let vol_id = vol.id.clone();
        let dirty_start = vol.dirty_bytes;
        self.confirm_writeback = None;
        self.busy[idx] = Some(SharedString::from("Flushing dirty blocks to the HDD\u{2026}"));
        self.busy_dirty_start[idx] = Some(dirty_start);
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { run_action(&["flush", &vol_id]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                app.busy_dirty_start[idx] = None;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ first setup wizard

    fn maybe_auto_wizard(&mut self, cx: &mut Context<Self>) {
        if self.wizard_seen || self.wizard.is_some() {
            return;
        }
        let Some(status) = &self.status else { return };
        self.wizard_seen = true;
        if status.volumes.is_empty() {
            self.wizard = Some(fresh_wizard());
            cx.notify();
        }
    }

    fn close_wizard(&mut self, cx: &mut Context<Self>) {
        if self.wizard.as_ref().is_some_and(|w| w.busy) {
            return;
        }
        self.wizard = None;
        cx.notify();
    }

    fn wizard_fetch(&mut self, cx: &mut Context<Self>) {
        if let Some(w) = self.wizard.as_mut() {
            if w.busy {
                return;
            }
            w.loading = true;
            w.load_error = None;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async {
                    run_helper(&["setup-candidates"]).and_then(|o| {
                        serde_json::from_str::<SetupCandidates>(&o).map_err(|e| format!("bad setup candidates JSON from helper: {e}"))
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let mut need_even = false;
                if let Some(w) = app.wizard.as_mut() {
                    w.loading = false;
                    match res {
                        Ok(c) => {
                            if let Some(cd) = &w.cache_dev {
                                if !c.cache_disks.iter().any(|d| &d.dev == cd && d.state == "ready") {
                                    w.cache_dev = None;
                                }
                            }
                            let mut kept_t: Vec<String> = Vec::new();
                            let mut kept_s: Vec<u64> = Vec::new();
                            for (i, t) in w.targets.iter().enumerate() {
                                if c.targets
                                    .iter()
                                    .any(|it| &it.dev == t && (it.state == "available" || it.state == "needs_unmount"))
                                {
                                    kept_t.push(t.clone());
                                    kept_s.push(w.sizes_mib.get(i).copied().unwrap_or(0));
                                }
                            }
                            if kept_t.len() != w.targets.len() {
                                need_even = true;
                            }
                            w.targets = kept_t;
                            w.sizes_mib = kept_s;
                            if w.sizes_mib.len() != w.targets.len() {
                                need_even = true;
                            }
                            w.candidates = Some(c);
                            w.load_error = None;
                        }
                        Err(e) => w.load_error = Some(e),
                    }
                }
                if need_even {
                    app.wizard_recompute_even();
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn wizard_goto(&mut self, step: SetupStep, cx: &mut Context<Self>) {
        let Some(w) = self.wizard.as_ref() else { return };
        if w.busy {
            return;
        }
        let ok = match step {
            SetupStep::Welcome | SetupStep::CacheDisk => true,
            SetupStep::Targets => w.cache_dev.is_some(),
            SetupStep::Finish => w.cache_dev.is_some() && !w.targets.is_empty(),
        };
        if !ok {
            return;
        }
        if let Some(w) = self.wizard.as_mut() {
            w.step = step;
            w.action_error = None;
        }
        cx.notify();
        if step == SetupStep::CacheDisk && self.wizard.as_ref().is_some_and(|w| w.candidates.is_none() && !w.loading) {
            self.wizard_fetch(cx);
        }
    }

    fn wizard_select_cache(&mut self, dev: String, cx: &mut Context<Self>) {
        let Some(w) = self.wizard.as_mut() else { return };
        if w.busy || w.loading {
            return;
        }
        let ready = w
            .candidates
            .as_ref()
            .map(|c| c.cache_disks.iter().any(|d| d.dev == dev && d.state == "ready"))
            .unwrap_or(false);
        if !ready {
            return;
        }
        if w.cache_dev.as_deref() == Some(dev.as_str()) {
            w.cache_dev = None;
        } else {
            w.cache_dev = Some(dev);
        }
        w.action_error = None;
        self.wizard_recompute_even();
        cx.notify();
    }

    fn wizard_toggle_target(&mut self, dev: String, cx: &mut Context<Self>) {
        let Some(w) = self.wizard.as_mut() else { return };
        if w.busy || w.loading {
            return;
        }
        if let Some(pos) = w.targets.iter().position(|t| t == &dev) {
            w.targets.remove(pos);
            if pos < w.sizes_mib.len() {
                w.sizes_mib.remove(pos);
            }
        } else {
            w.targets.push(dev);
            w.sizes_mib.push(0);
        }
        w.action_error = None;
        self.wizard_recompute_even();
        cx.notify();
    }

    /// Reset every selected disk to an equal share of the cache-data pool.
    fn wizard_recompute_even(&mut self) {
        let Some(w) = self.wizard.as_mut() else { return };
        let n = w.targets.len();
        if n == 0 {
            w.sizes_mib.clear();
            return;
        }
        let pool = match (&w.candidates, &w.cache_dev) {
            (Some(c), Some(cd)) => wizard_pool_mib(c, cd, n),
            _ => 0,
        };
        let even = wizard_even_mib(pool, n);
        w.sizes_mib = vec![even; n];
    }

    /// Raise or lower the cache share of one selected disk (step 512 MiB in the UI).
    /// Each disk stays at or above 1 GiB; raising one takes the space from the other
    /// disks (largest first), lowering one leaves the freed space unallocated.
    fn wizard_adjust_size(&mut self, idx: usize, delta_mib: i64, cx: &mut Context<Self>) {
        let Some(w) = self.wizard.as_mut() else { return };
        if w.busy || w.loading {
            return;
        }
        let n = w.targets.len();
        if idx >= n || w.sizes_mib.len() != n {
            return;
        }
        let pool = match (&w.candidates, &w.cache_dev) {
            (Some(c), Some(cd)) => wizard_pool_mib(c, cd, n),
            _ => return,
        };
        let min = 1024u64;
        if pool < min * n as u64 {
            return;
        }
        let cur = w.sizes_mib[idx];
        let new = if delta_mib >= 0 {
            (cur + delta_mib as u64).min(pool - min * (n as u64 - 1))
        } else {
            cur.saturating_sub((-delta_mib) as u64).max(min)
        };
        if new == cur {
            return;
        }
        w.sizes_mib[idx] = new;
        if new > cur {
            let mut over = w.sizes_mib.iter().sum::<u64>().saturating_sub(pool);
            while over > 0 {
                let Some((big, _)) = w
                    .sizes_mib
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| *i != idx && **s > min)
                    .max_by_key(|(_, s)| **s)
                else {
                    break;
                };
                let take = (w.sizes_mib[big] - min).min(over);
                w.sizes_mib[big] -= take;
                over -= take;
            }
        }
        w.action_error = None;
        cx.notify();
    }

    fn wizard_run(&mut self, cx: &mut Context<Self>) {
        let Some(w) = self.wizard.as_ref() else { return };
        if w.busy || w.result.is_some() {
            return;
        }
        let Some(cache) = w.cache_dev.clone() else { return };
        if w.targets.is_empty() {
            return;
        }
        let targets = w.targets.join(",");
        let sizes = if w.sizes_mib.len() == w.targets.len() {
            w.sizes_mib.iter().map(|m| m.to_string()).collect::<Vec<_>>().join(",")
        } else {
            String::new()
        };
        if let Some(w) = self.wizard.as_mut() {
            w.busy = true;
            w.action_error = None;
        }
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { run_action(&["setup", &cache, &targets, &sizes]) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let ok = res.ok;
                let msg = res.message;
                if let Some(w) = app.wizard.as_mut() {
                    w.busy = false;
                    if ok {
                        w.result = Some(msg.clone());
                        w.action_error = None;
                    } else {
                        w.action_error = Some(msg.clone());
                    }
                }
                app.push_log(
                    format!("First setup {}: {}", if ok { "finished" } else { "failed" }, msg),
                    if ok { ToastKind::Ok } else { ToastKind::Err },
                );
                if ok {
                    app.refresh(cx);
                } else {
                    app.wizard_fetch(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ settings

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        if self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            return;
        }
        self.page = Page::Settings;
        self.settings_error = None;
        // Re-read the desktop preference in case it changed while the app was open.
        self.system_checked = None;
        apply_theme(&self.settings);
        cx.notify();
    }

    fn after_settings_change(&mut self, cx: &mut Context<Self>) {
        apply_theme(&self.settings);
        self.poll_ms.store(self.settings.poll_secs * 1000, Ordering::Relaxed);
        self.settings_error = save_settings(&self.settings).err();
        cx.notify();
    }

    fn set_theme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.settings.theme = mode;
        self.after_settings_change(cx);
    }

    fn set_accent(&mut self, accent: AccentChoice, cx: &mut Context<Self>) {
        self.settings.accent = accent;
        self.after_settings_change(cx);
    }

    fn set_poll_secs(&mut self, secs: u64, cx: &mut Context<Self>) {
        self.settings.poll_secs = secs;
        self.after_settings_change(cx);
    }

    fn set_bench_secs(&mut self, secs: u64, cx: &mut Context<Self>) {
        self.settings.bench_secs = secs;
        self.after_settings_change(cx);
    }

    fn toggle_confirm_writeback(&mut self, cx: &mut Context<Self>) {
        self.settings.confirm_writeback = !self.settings.confirm_writeback;
        if !self.settings.confirm_writeback {
            self.confirm_writeback = None;
        }
        self.after_settings_change(cx);
    }

    fn toggle_confirm_deactivate(&mut self, cx: &mut Context<Self>) {
        self.settings.confirm_deactivate = !self.settings.confirm_deactivate;
        self.after_settings_change(cx);
    }

    fn reset_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = Settings::default();
        self.sidebar_collapsed = false;
        self.system_dark = None;
        self.system_checked = None;
        self.confirm_writeback = None;
        self.capture_shortcut = None;
        self.after_settings_change(cx);
        self.rebind_shortcuts(cx);
    }

    // ------------------------------------------------------------ add disk

    fn open_add_disk(&mut self, cx: &mut Context<Self>) {
        if self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            return;
        }
        self.add_disk = Some(AddDiskUi { choices: None, loading: true, error: None, selected: None, busy: false, action_error: None });
        self.fetch_choices(cx);
        cx.notify();
    }

    fn close_add_disk(&mut self, cx: &mut Context<Self>) {
        if self.add_disk.as_ref().is_some_and(|a| a.busy) {
            return;
        }
        self.add_disk = None;
        cx.notify();
    }

    fn fetch_choices(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async {
                    run_helper(&["candidates"]).and_then(|o| {
                        serde_json::from_str::<DiskChoices>(&o).map_err(|e| format!("bad candidates JSON from helper: {e}"))
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(ui) = app.add_disk.as_mut() {
                    ui.loading = false;
                    match res {
                        Ok(choices) => {
                            if let Some(sel) = &ui.selected {
                                let ok = choices
                                    .items
                                    .iter()
                                    .any(|i| &i.dev == sel && (i.state == "available" || i.state == "needs_unmount"));
                                if !ok {
                                    ui.selected = None;
                                }
                            }
                            ui.choices = Some(choices);
                            ui.error = None;
                        }
                        Err(e) => ui.error = Some(e),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_disk(&mut self, dev: String, cx: &mut Context<Self>) {
        if let Some(ui) = self.add_disk.as_mut() {
            if !ui.busy && !ui.loading {
                if ui.selected.as_deref() == Some(dev.as_str()) {
                    ui.selected = None;
                } else {
                    ui.selected = Some(dev);
                }
                ui.action_error = None;
                cx.notify();
            }
        }
    }

    fn confirm_add_disk(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.add_disk.as_ref() else { return };
        if ui.busy || ui.loading {
            return;
        }
        let Some(dev) = ui.selected.clone() else { return };
        if let Some(ui) = self.add_disk.as_mut() {
            ui.busy = true;
            ui.action_error = None;
        }
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { run_action(&["add-disk", &dev]) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if res.ok {
                    app.add_disk = None;
                    app.show_toast(res.message, ToastKind::Ok, cx);
                    app.refresh(cx);
                } else if let Some(ui) = app.add_disk.as_mut() {
                    ui.busy = false;
                    ui.action_error = Some(res.message);
                    app.fetch_choices(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ guide / cache on-off

    /// Switch the main view. Sidebar items never open popups; only Add disk,
    /// Benchmark and the confirmation prompts stay as dialogs over the dashboard.
    fn persist_ui(&mut self) {
        if let Err(e) = save_settings(&self.settings) {
            self.settings_error = Some(e);
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        self.settings.sidebar_compact = self.sidebar_collapsed;
        self.persist_ui();
        cx.notify();
    }

    fn go_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.wizard.as_ref().is_some_and(|w| w.busy) || self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            return;
        }
        self.add_disk = None;
        self.confirm_writeback = None;
        self.deactivate_confirm = None;
        self.remove_confirm = None;
        self.stop_confirm = None;
        self.bench = None;
        self.wizard = None;
        let key = page_key(page);
        if self.settings.last_page != key {
            self.settings.last_page = key.to_string();
            self.persist_ui();
        }
        match page {
            Page::Dashboard => {
                self.page = Page::Dashboard;
                cx.notify();
            }
            Page::Disks => {
                self.page = Page::Disks;
                self.fetch_disks(cx);
            }
            Page::Activity => {
                self.page = Page::Activity;
                cx.notify();
            }
            Page::Guide(tab) => {
                self.page = Page::Guide(tab);
                cx.notify();
            }
            Page::Health => {
                self.page = Page::Health;
                self.fetch_check(cx);
            }
            Page::Settings => self.open_settings(cx),
        }
    }

    fn watch_system_theme(&mut self, cx: &mut Context<Self>) {
        if self.settings.theme != ThemeMode::System {
            return;
        }
        if self.system_checked.is_some_and(|t| t.elapsed().as_secs() < 5) {
            return;
        }
        self.system_checked = Some(std::time::Instant::now());
        let dark = system_prefers_dark();
        if self.system_dark != Some(dark) {
            self.system_dark = Some(dark);
            apply_theme(&self.settings);
            cx.notify();
        }
    }

    fn fetch_check(&mut self, cx: &mut Context<Self>) {
        self.check_loading = true;
        self.check_fetched = Some(std::time::Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async {
                    run_helper(&["check"]).and_then(|o| {
                        serde_json::from_str::<CheckReport>(&o).map_err(|e| format!("bad check JSON from helper: {e}"))
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.check_loading = false;
                match res {
                    Ok(r) => {
                        app.check = Some(r);
                        app.check_error = None;
                    }
                    Err(e) => app.check_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn maybe_fetch_check(&mut self, cx: &mut Context<Self>) {
        if self.check_loading || self.page != Page::Health {
            return;
        }
        if self.check_fetched.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            self.fetch_check(cx);
        }
    }

    fn request_remove(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.busy.get(idx).is_none_or(|b| b.is_some()) {
            return;
        }
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else { return };
        if vol.assembled {
            self.show_toast("Deactivate the cache before removing the disk from it.", ToastKind::Err, cx);
            return;
        }
        self.remove_confirm = Some(idx);
        cx.notify();
    }

    fn confirm_remove(&mut self, idx: usize, cx: &mut Context<Self>) {
        self.remove_confirm = None;
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else { return };
        let vol_id = vol.id.clone();
        self.busy[idx] = Some(SharedString::from("Removing from the cache\u{2026}"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { run_action(&["remove-disk", &vol_id]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_smart_test(&mut self, dev: String, cx: &mut Context<Self>) {
        if self.smart_starting.is_some() {
            return;
        }
        self.smart_starting = Some(dev.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let disk = dev.trim_start_matches("/dev/").to_string();
            let res = cx.background_executor().spawn(async move { run_action(&["smart-test", &disk]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.smart_starting = None;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.fetch_check(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn note_smart_trends(&mut self, report: &DiskReport, cx: &mut Context<Self>) {
        let mut alerts: Vec<String> = Vec::new();
        for d in &report.disks {
            let cur = [d.reallocated_sectors, d.pending_sectors, d.uncorrectable_sectors, d.media_errors];
            if let Some(prev) = self.smart_seen.get(&d.dev) {
                let diffs = smart_diffs(*prev, cur);
                if !diffs.is_empty() {
                    alerts.push(format!("{}: {}", d.model, diffs.join(", ")));
                }
            }
            self.smart_seen.insert(d.dev.clone(), cur);
        }
        if !alerts.is_empty() {
            let body = format!("{}. Back up important files and open Health.", alerts.join("; "));
            let _ = Command::new("/usr/bin/notify-send")
                .args(["-a", "TCache", "-u", "critical", "Disk health got worse", &body])
                .spawn();
            self.show_toast(format!("Disk health got worse \u{2014} {}", body), ToastKind::Err, cx);
        }
    }

    fn diagnostics_json(&self) -> (String, usize) {
        let bundle = serde_json::json!({
            "app": "TCache",
            "version": APP_VERSION,
            "generated_at": local_datetime(now_epoch()),
            "settings": self.settings,
            "status": self.status,
            "check": self.check,
            "disks": self.disks,
            "benchmarks": self.bench_records,
        });
        let text = serde_json::to_string_pretty(&bundle).unwrap_or_else(|_| "{}".to_string());
        let len = text.len();
        (text, len)
    }

    fn confirm_stop(&mut self, idx: usize, action: StopAction, cx: &mut Context<Self>) {
        self.stop_confirm = None;
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else { return };
        let vol_id = vol.id.clone();
        self.busy[idx] = Some(SharedString::from(match action {
            StopAction::Activate => "Stopping containers & activating the cache\u{2026}",
            StopAction::Deactivate => "Stopping containers & deactivating the cache\u{2026}",
            StopAction::Unmount => "Stopping containers & unmounting the folder\u{2026}",
        }));
        match action {
            StopAction::Activate => self.activate_hint[idx] = None,
            StopAction::Deactivate => self.deactivate_hint[idx] = None,
            StopAction::Unmount => {
                self.unmount_hint = None;
                self.mount_busy = Some(vol_id.clone());
            }
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let helper_action = match action {
                StopAction::Activate => "stop-blockers-activate",
                StopAction::Deactivate => "stop-blockers-deactivate",
                StopAction::Unmount => "stop-blockers-unmount",
            };
            let res = cx.background_executor().spawn(async move { run_action(&[helper_action, &vol_id]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                let hint = if res.ok { None } else { container_hint(&res.message) };
                match action {
                    StopAction::Activate => app.activate_hint[idx] = hint,
                    StopAction::Deactivate => app.deactivate_hint[idx] = hint,
                    StopAction::Unmount => {
                        app.mount_busy = None;
                        if hint.is_some() {
                            app.unmount_hint = app.status.as_ref().and_then(|s| s.volumes.get(idx)).map(|v| v.id.clone());
                        }
                    }
                }
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn shortcut_stroke(&self, key: &str) -> String {
        self.settings.shortcuts.get(key).cloned().unwrap_or_else(|| shortcut_default(key).to_string())
    }

    fn rebind_shortcuts(&self, cx: &mut Context<Self>) {
        let shortcuts = self.settings.shortcuts.clone();
        cx.defer(move |cx| apply_shortcut_bindings(cx, &shortcuts));
    }

    /// Interceptor: while a shortcut is being recorded, the next key press becomes its
    /// binding (and wins over any existing action). Returns true when the key was used.
    fn handle_capture_shortcut(&mut self, stroke: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(action_key) = self.capture_shortcut else { return false };
        let lower = stroke.key.to_ascii_lowercase();
        if matches!(lower.as_str(), "shift" | "control" | "ctrl" | "alt" | "platform" | "function" | "super" | "meta" | "cmd" | "command" | "option") {
            return true; // wait for the actual key, swallow the modifier event
        }
        let new_stroke = stroke.unparse(gpui::OperatingSystem::Linux).to_ascii_lowercase();
        if new_stroke == "tab" || new_stroke == "shift-tab" {
            self.show_toast("Tab and Shift+Tab are reserved for moving focus.", ToastKind::Err, cx);
            self.capture_shortcut = None;
            cx.notify();
            return true;
        }
        let old = self.shortcut_stroke(action_key);
        let conflict = SHORTCUTS
            .iter()
            .find(|d| d.key != action_key && self.shortcut_stroke(d.key) == new_stroke)
            .map(|d| d.key);
        self.settings.shortcuts.insert(action_key.to_string(), new_stroke.clone());
        if let Some(other) = conflict {
            // swap so no two actions share a key
            self.settings.shortcuts.insert(other.to_string(), old);
        }
        self.capture_shortcut = None;
        let _ = save_settings(&self.settings);
        let label = SHORTCUTS.iter().find(|d| d.key == action_key).map(|d| d.label).unwrap_or("");
        self.show_toast(format!("Shortcut for \u{201c}{}\u{201d} is now {}.", label, pretty_shortcut(&new_stroke)), ToastKind::Ok, cx);
        self.rebind_shortcuts(cx);
        cx.notify();
        true
    }

    fn close_overlay(&mut self, cx: &mut Context<Self>) {
        if self.wizard.as_ref().is_some_and(|w| w.busy) || self.add_disk.as_ref().is_some_and(|a| a.busy) || self.bench.as_ref().is_some_and(|b| b.run.is_some() && false) {
            return;
        }
        if self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            self.bench_cancel.store(true, Ordering::Relaxed);
        }
        let had = self.wizard.is_some() || self.add_disk.is_some() || self.confirm_writeback.is_some() || self.deactivate_confirm.is_some() || self.remove_confirm.is_some() || self.stop_confirm.is_some() || self.bench.is_some();
        self.wizard = None;
        self.add_disk = None;
        self.confirm_writeback = None;
        self.deactivate_confirm = None;
        self.remove_confirm = None;
        self.stop_confirm = None;
        self.bench = None;
        if had {
            cx.notify();
        }
    }

    fn maybe_fetch_disks(&mut self, cx: &mut Context<Self>) {
        if self.disks_loading {
            return;
        }
        if self.disks_fetched.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            self.fetch_disks(cx);
        }
    }

    fn fetch_disks(&mut self, cx: &mut Context<Self>) {
        self.disks_loading = true;
        self.disks_fetched = Some(std::time::Instant::now());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async {
                    run_helper(&["disks"]).and_then(|o| {
                        serde_json::from_str::<DiskReport>(&o).map_err(|e| format!("bad disks JSON from helper: {e}"))
                    })
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.disks_loading = false;
                match res {
                    Ok(r) => {
                        let report = r.clone();
                        app.disks = Some(r);
                        app.disks_error = None;
                        app.note_smart_trends(&report, cx);
                    }
                    Err(e) => app.disks_error = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn request_deactivate(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.busy.get(idx).is_none_or(|b| b.is_some()) {
            return;
        }
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return;
        };
        if !vol.assembled {
            self.deactivate_confirm = None;
            cx.notify();
            return;
        }
        let vol_id = vol.id.clone();
        let dirty_start = vol.dirty_bytes;
        self.busy[idx] = Some(SharedString::from("Flushing dirty blocks and detaching the cache\u{2026}"));
        self.busy_dirty_start[idx] = Some(dirty_start);
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { run_action(&["deactivate", &vol_id]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                app.busy_dirty_start[idx] = None;
                app.deactivate_confirm = None;
                let hint = if res.ok { None } else { container_hint(&res.message) };
                app.deactivate_hint[idx] = hint;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn request_activate(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.busy.get(idx).is_none_or(|b| b.is_some()) {
            return;
        }
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return;
        };
        if vol.assembled && vol.mounted_through_cache {
            return;
        }
        let vol_id = vol.id.clone();
        self.busy[idx] = Some(SharedString::from("Switching the volume back to the cache\u{2026}"));
        self.toast = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { run_action(&["activate", &vol_id]) }).await;
            let _ = this.update(cx, |app, cx| {
                app.busy[idx] = None;
                let hint = if res.ok { None } else { container_hint(&res.message) };
                app.activate_hint[idx] = hint;
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn request_mount_action(&mut self, vol_id: String, mount: bool, cx: &mut Context<Self>) {
        if self.mount_busy.is_some() {
            return;
        }
        self.mount_busy = Some(vol_id.clone());
        if !mount {
            self.unmount_hint = None;
        }
        self.toast = None;
        cx.notify();
        let vol_for_hint = vol_id.clone();
        cx.spawn(async move |this, cx| {
            let id = vol_id.clone();
            let res = cx
                .background_executor()
                .spawn(async move {
                    let action = if mount { "mount-volume" } else { "unmount-volume" };
                    run_action(&[action, &id])
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.mount_busy = None;
                if res.ok {
                    app.unmount_hint = None;
                } else if !mount && container_hint(&res.message).is_some() {
                    app.unmount_hint = Some(vol_for_hint);
                }
                let kind = if res.ok { ToastKind::Ok } else { ToastKind::Err };
                app.show_toast(res.message, kind, cx);
                app.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ benchmark

    fn open_benchmark(&mut self, idx: usize, cx: &mut Context<Self>) {
        if self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            return;
        }
        let duration_s = self.bench.as_ref().map(|b| b.duration_s).unwrap_or(self.settings.bench_secs);
        self.bench = Some(BenchUi { volume_idx: idx, duration_s, run: None, error: None });
        cx.notify();
    }

    fn close_benchmark(&mut self, cx: &mut Context<Self>) {
        if self.bench.as_ref().is_some_and(|b| b.run.is_some()) {
            self.bench_cancel.store(true, Ordering::Relaxed);
        }
        self.bench = None;
        cx.notify();
    }

    fn set_bench_duration(&mut self, secs: u64, cx: &mut Context<Self>) {
        if let Some(ui) = self.bench.as_mut() {
            if ui.run.is_none() {
                ui.duration_s = secs;
                cx.notify();
            }
        }
    }

    fn start_benchmark(&mut self, cx: &mut Context<Self>) {
        let Some(ui) = self.bench.as_ref() else { return };
        if ui.run.is_some() {
            return;
        }
        let idx = ui.volume_idx;
        let duration_s = ui.duration_s;
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else { return };
        if !vol.assembled || !vol.mounted_through_cache {
            let msg = format!("{} is not cached in this boot \u{2014} the benchmark needs the cache to be active.", vol.id);
            if let Some(ui) = self.bench.as_mut() {
                ui.error = Some(msg);
            }
            cx.notify();
            return;
        }
        if !bench::has_free_space(&vol.mount, bench::TEST_FILE_SIZE + 256 * 1024 * 1024) {
            if let Some(ui) = self.bench.as_mut() {
                ui.error = Some(format!("Not enough free space on {} for the 512 MiB test file.", vol.mount));
            }
            cx.notify();
            return;
        }
        let mount = vol.mount.clone();
        let vol_id = vol.id.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.bench_cancel = cancel.clone();
        if let Some(ui) = self.bench.as_mut() {
            ui.error = None;
            ui.run = Some(BenchRunView { step: 0, phases: Vec::new() });
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let duration = Duration::from_secs(duration_s);

            let set_step = |this: &gpui::WeakEntity<CacheApp>, cx: &mut gpui::AsyncApp, step: usize| -> bool {
                this.update(cx, |app, cx| {
                    if let Some(ui) = app.bench.as_mut() {
                        if let Some(run) = ui.run.as_mut() {
                            run.step = step;
                            cx.notify();
                            return true;
                        }
                    }
                    false
                })
                .unwrap_or(false)
            };
            let fail = |this: &gpui::WeakEntity<CacheApp>, cx: &mut gpui::AsyncApp, msg: String| {
                let _ = this.update(cx, |app, cx| {
                    if let Some(ui) = app.bench.as_mut() {
                        ui.run = None;
                        ui.error = Some(msg);
                        cx.notify();
                    }
                });
            };

            macro_rules! cleanup {
                () => {{
                    let m = mount.clone();
                    let _ = cx.background_executor().spawn(async move { bench::remove_file_checked(&m) }).await;
                }};
            }

            macro_rules! read_pass {
                ($next_step:expr, $run:path, $delta:ident, $view:ident) => {{
                    let vid = vol_id.clone();
                    let before = cx.background_executor().spawn(async move { fetch_volume_counters(&vid) }).await;
                    let m = mount.clone();
                    let c = cancel.clone();
                    let outcome = cx.background_executor().spawn(async move { $run(&m, bench::TEST_FILE_SIZE, duration, &c) }).await;
                    let vid = vol_id.clone();
                    let after = cx.background_executor().spawn(async move { fetch_volume_counters(&vid) }).await;
                    let outcome = match outcome {
                        Ok(r) => r,
                        Err(e) => {
                            cleanup!();
                            if !cancel.load(Ordering::Relaxed) {
                                fail(&this, cx, e);
                            }
                            return;
                        }
                    };
                    if outcome.cancelled || cancel.load(Ordering::Relaxed) {
                        cleanup!();
                        return;
                    }
                    let view = $view(&outcome, $delta(before.as_ref(), after.as_ref()));
                    let ok = this
                        .update(cx, |app, cx| {
                            if let Some(ui) = app.bench.as_mut() {
                                if let Some(run) = ui.run.as_mut() {
                                    run.phases.push(view);
                                    run.step = $next_step;
                                    cx.notify();
                                    return true;
                                }
                            }
                            false
                        })
                        .unwrap_or(false);
                    if !ok {
                        cleanup!();
                        return;
                    }
                }};
            }

            // step 0: write the 512 MiB test file and fsync it
            let m = mount.clone();
            let c = cancel.clone();
            let prep = cx.background_executor().spawn(async move { bench::prepare_file(&m, bench::TEST_FILE_SIZE, &c) }).await;
            if let Err(e) = prep {
                if !cancel.load(Ordering::Relaxed) {
                    fail(&this, cx, e);
                }
                return;
            }
            if cancel.load(Ordering::Relaxed) || !set_step(&this, cx, 1) {
                cleanup!();
                return;
            }

            // steps 1-3: sequential read, random 4 KiB read, sequential write
            read_pass!(2, bench::seq_read, read_cache_delta, bench_view_seq_read);
            read_pass!(3, bench::rand_read, read_cache_delta, bench_view_rand_read);
            read_pass!(4, bench::seq_write, write_cache_delta, bench_view_seq_write);

            // step 4: remove the test file, then publish the result
            let _ = set_step(&this, cx, 4);
            cleanup!();
            let _ = this.update(cx, |app, cx| {
                let phases = {
                    if let Some(ui) = app.bench.as_mut() {
                        let Some(run) = ui.run.as_mut() else { return };
                        run.step = BENCH_DONE;
                        run.phases.clone()
                    } else {
                        return;
                    }
                };
                if let Some(hist) = app.bench_history.get_mut(idx) {
                    hist.insert(0, BenchHistoryEntry { when: local_hms(now_epoch()), duration_s, phases: phases.clone() });
                    hist.truncate(BENCH_HISTORY_MAX);
                }
                let now = now_epoch();
                let (vol_id, vol_mode) = app
                    .status
                    .as_ref()
                    .and_then(|s| s.volumes.get(idx))
                    .map(|v| (v.id.clone(), v.mode.clone()))
                    .unwrap_or((String::new(), String::new()));
                let num = |kw: &str| phases.iter().find(|p| p.title.contains(kw)).map(|p| parse_leading_num(&p.main)).unwrap_or(0.0);
                let rec = BenchRecord {
                    volume: vol_id.clone(),
                    at: local_datetime(now),
                    mode: match vol_mode.as_str() {
                        "writeback" => "write-back".to_string(),
                        "writethrough" => "write-through".to_string(),
                        other => other.to_string(),
                    },
                    duration_s,
                    seq_read_mbs: num("Sequential read"),
                    rand_read_iops: num("Random"),
                    seq_write_mbs: num("Sequential write"),
                };
                app.bench_records.insert(0, rec);
                let mut seen = 0usize;
                app.bench_records.retain(|r| {
                    if r.volume == vol_id {
                        seen += 1;
                        seen <= 20
                    } else {
                        true
                    }
                });
                let _ = save_bench_records(&app.bench_records);
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ render pieces

    fn live_status(&self) -> (u32, String) {
        if self.error.is_some() && self.status.is_some() {
            (pal().accent, "Helper unreachable \u{2014} showing last snapshot".to_string())
        } else if self.error.is_some() {
            (pal().red, "Helper unreachable".to_string())
        } else if self.status.is_some() {
            (pal().green, format!("Live \u{00b7} auto refresh {} s", self.settings.poll_secs))
        } else {
            (pal().accent, "Connecting\u{2026}".to_string())
        }
    }

    fn sidebar_active(&self) -> &'static str {
        match self.page {
            Page::Dashboard => "dashboard",
            Page::Disks => "disks",
            Page::Activity => "activity",
            Page::Guide(GuideTab::Setup) => "guide-first-setup",
            Page::Guide(GuideTab::Control) => "guide-control",
            Page::Guide(GuideTab::Recovery) => "guide-recovery",
            Page::Health => "health",
            Page::Settings => "settings",
        }
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.sidebar_active();
        let (dot, live_text) = self.live_status();
        let compact = self.sidebar_collapsed;

        let mut bar = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(sidebar_width(compact)))
            .h_full()
            .px(px(if compact { 10. } else { 12. }))
            .py(px(16.));

        if compact {
            bar = bar.child(div().flex().justify_center().pb(px(16.)).child(sidebar_toggle(
                true,
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.toggle_sidebar(cx);
                }),
            )));
        } else {
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .pb(px(20.))
                    .child(logo_tile())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).whitespace_nowrap().child("TCache"))
                            .child(div().text_size(px(12.)).text_color(rgb(pal().text_3)).whitespace_nowrap().child("dm-cache manager")),
                    )
                    .child(sidebar_toggle(
                        false,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.toggle_sidebar(cx);
                        }),
                    )),
            );
        }

        let group = |label: &'static str, items: Vec<gpui::AnyElement>| sidebar_group(label, compact, items);

        bar.child(
            div()
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(group(
                    if compact { "" } else { "CACHE" },
                    vec![
                        sidebar_item(
                            "dashboard",
                            "Dashboard",
                            ICON_GAUGE,
                            active == "dashboard",
                            compact,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.go_page(Page::Dashboard, cx);
                            }),
                        )
                        .into_any_element(),
                        sidebar_item(
                            "disks",
                            "Disks",
                            ICON_HDD,
                            active == "disks",
                            compact,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.go_page(Page::Disks, cx);
                            }),
                        )
                        .into_any_element(),
                        sidebar_item(
                            "activity",
                            "Activity",
                            ICON_HISTORY,
                            active == "activity",
                            compact,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.go_page(Page::Activity, cx);
                            }),
                        )
                        .into_any_element(),
                    ],
                ))
                .child(group(
                    "SYSTEM",
                    vec![
                        sidebar_item(
                            "health",
                            "Health",
                            ICON_HEART_PULSE,
                            active == "health",
                            compact,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.go_page(Page::Health, cx);
                            }),
                        )
                        .into_any_element(),
                        sidebar_item(
                            "settings",
                            "Settings",
                            ICON_SLIDERS,
                            active == "settings",
                            compact,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.go_page(Page::Settings, cx);
                            }),
                        )
                        .into_any_element(),
                    ],
                )),
        )
        .child(div().flex_1())
        .child(
            div().pb(px(14.)).child(group(
                "SUPPORT",
                vec![
                    sidebar_item(
                        "guide-first-setup",
                        "First setup",
                        ICON_LIST_CHECKS,
                        active == "guide-first-setup",
                        compact,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.go_page(Page::Guide(GuideTab::Setup), cx);
                        }),
                    )
                    .into_any_element(),
                    sidebar_item(
                        "guide-control",
                        "Activate & deactivate",
                        ICON_POWER,
                        active == "guide-control",
                        compact,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.go_page(Page::Guide(GuideTab::Control), cx);
                        }),
                    )
                    .into_any_element(),
                    sidebar_item(
                        "guide-recovery",
                        "Recovery & tips",
                        ICON_HELP,
                        active == "guide-recovery",
                        compact,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.go_page(Page::Guide(GuideTab::Recovery), cx);
                        }),
                    )
                    .into_any_element(),
                ],
            )),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(if compact { 0. } else { 10. }))
                .py(px(8.))
                .when(compact, |d| d.justify_center())
                .border_t_1()
                .border_color(rgb(pal().border_soft))
                .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(dot)))
                .when(!compact, |d| d.child(div().text_size(px(12.)).text_color(rgb(pal().text_2)).child(live_text))),
        )
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let device_subtitle = match &self.status {
            Some(s) if !s.cache_info.model.is_empty() => format!(
                "{} \u{00b7} {} \u{00b7} caching {} HDDs",
                s.cache_info.model.trim(),
                fmt_bytes(s.cache_info.capacity_bytes),
                s.volumes.len()
            ),
            _ => "SSD cache for hard disks \u{00b7} write-back dashboard".to_string(),
        };
        let (title, subtitle): (&'static str, String) = match self.page {
            Page::Dashboard => ("Dashboard", device_subtitle),
            Page::Disks => ("Disks", "Every drive, its partitions, free space and SMART health".to_string()),
            Page::Activity => ("Activity", "Actions from this session, newest first".to_string()),
            Page::Guide(GuideTab::Setup) => ("First setup", "What the cache does and how it works".to_string()),
            Page::Guide(GuideTab::Control) => ("Activate & deactivate", "Turning the cache on or off, and adding another disk".to_string()),
            Page::Guide(GuideTab::Recovery) => ("Recovery & tips", "What to do if something goes wrong".to_string()),
            Page::Health => ("Health", "Checks on the cache, boot setup and drives".to_string()),
            Page::Settings => ("Settings", "Appearance, refresh, benchmark default and confirmation prompts".to_string()),
        };

        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(72.))
            .px(px(24.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(pal().border_soft))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(title))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child(subtitle)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .when(self.page == Page::Dashboard, |d| {
                        d.child(primary_button(
                            "add-disk-button",
                            "Add disk",
                            Some(ICON_PLUS),
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.open_add_disk(cx);
                            }),
                        ))
                    })
                    .child(secondary_button(
                        "refresh-button",
                        "Refresh",
                        Some("R"),
                        Some(ICON_REFRESH),
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.refresh(cx);
                            cx.notify();
                        }),
                    )),
            )
    }

    /// (critical, summary) when any drive reports SMART trouble (failed or bad sectors).
    fn disk_warning(&self) -> Option<(bool, String)> {
        let report = self.disks.as_ref()?;
        let mut critical = false;
        let mut lines: Vec<String> = Vec::new();
        for d in &report.disks {
            let issues: Vec<&str> = d
                .health_detail
                .split(" \u{00b7} ")
                .filter(|p| p.contains("sectors") || p.contains("media errors"))
                .collect();
            if d.health == "failed" || !issues.is_empty() {
                if d.health == "failed" {
                    critical = true;
                    lines.push(format!("{} \u{2014} SMART failed", d.model));
                } else {
                    lines.push(format!("{} \u{2014} {}", d.model, issues.join(" \u{00b7} ")));
                }
            }
        }
        if lines.is_empty() {
            None
        } else {
            Some((critical, lines.join("; ")))
        }
    }

    fn render_disk_warning(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (critical, text) = self.disk_warning()?;
        let (fg, bg, bd) = if critical {
            (pal().red_text, pal().red_tint, pal().red_border)
        } else {
            (pal().accent_text, pal().accent_tint, pal().accent_border)
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(10.))
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(bd))
                .px(px(14.))
                .py(px(10.))
                .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(if critical { pal().red } else { pal().accent })))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_size(px(13.)).line_height(px(18.)).text_color(rgb(fg)).child(format!("Drive health warning: {text}.")))
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(rgb(pal().text_2))
                                .child("Back up important files first. Pending sectors can clear after a full surface rewrite; reallocated sectors are permanent. Run a long self-test on the Health page."),
                        ),
                )
                .child(quiet_button(
                    "disk-warning-open",
                    "Open Disks",
                    true,
                    cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.go_page(Page::Disks, cx);
                    }),
                ))
                .child(quiet_button(
                    "disk-warning-health",
                    "Open Health",
                    true,
                    cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.go_page(Page::Health, cx);
                    }),
                ))
                .into_any_element(),
        )
    }

    fn render_activity_page(&self) -> gpui::AnyElement {
        let plural = if self.log.len() == 1 { "" } else { "s" };
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(if self.log.is_empty() { pal().text_3 } else { pal().green })))
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().text))
                            .child(format!("{} action{} this session", self.log.len(), plural)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(pal().text_3))
                            .child("Everything is kept in memory for this app session only"),
                    ),
            );
        if self.log.is_empty() {
            col = col.child(
                div()
                    .rounded(px(16.))
                    .bg(rgb(pal().surface))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .px(px(20.))
                    .py(px(24.))
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(rgb(pal().text_3))
                    .child("No actions yet. Mode switches, flushing, deactivate/activate, adding or removing disks and first setup show up here with their result."),
            );
        } else {
            let mut rows = div().flex().flex_col();
            for (i, e) in self.log.iter().enumerate() {
                let color = match e.kind {
                    ToastKind::Ok => pal().green,
                    ToastKind::Err => pal().red,
                };
                rows = rows.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .py(px(10.))
                        .when(i > 0, |d| d.border_t_1().border_color(rgb(pal().border_soft)))
                        .child(div().flex_none().w(px(64.)).font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_3)).child(e.time.clone()))
                        .child(div().flex_none().mt(px(6.)).size(px(8.)).rounded(px(3.)).bg(rgb(color)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(13.))
                                .line_height(px(19.))
                                .text_color(rgb(pal().text_2))
                                .child(e.text.clone()),
                        ),
                );
            }
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(16.))
                    .bg(rgb(pal().surface))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .px(px(20.))
                    .py(px(6.))
                    .child(rows),
            );
        }
        col.into_any_element()
    }

    fn render_overview(&self, content_w: f32) -> impl IntoElement {
        let (mut hits, mut misses, mut used, mut total, mut dirty, mut dirty_blocks) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
        if let Some(status) = &self.status {
            for v in status.volumes.iter() {
                if v.assembled {
                    hits += v.read_hits;
                    misses += v.read_misses;
                    dirty += v.dirty_bytes;
                    dirty_blocks += v.dirty_blocks;
                }
                used += v.cache_used_bytes;
                total += v.cache_data_bytes;
            }
        }
        let reads = hits + misses;
        let hit_rate = if reads > 0 { hits as f64 / reads as f64 * 100.0 } else { 0.0 };
        let hit_value = if reads > 0 { format!("{hit_rate:.1}%") } else { "\u{2014}".to_string() };
        let hit_sub = if reads > 0 {
            format!("{} of {} reads", fmt_num(hits), fmt_num(reads))
        } else {
            "No reads yet".to_string()
        };

        let used_pct = util_pct(used, total);
        let usage_value = format!("{:.1} / {:.1} GiB", used as f64 / 1073741824.0, total as f64 / 1073741824.0);
        let usage_sub = format!("{:.0}% used", used_pct);

        let dirty_value = if dirty > 0 { fmt_mb(dirty) } else { "0 MiB".to_string() };
        let dirty_sub = if dirty_blocks > 0 {
            format!("{} blocks waiting", fmt_num(dirty_blocks))
        } else {
            "All writes on HDD".to_string()
        };

        let a = stat_tile("Read hit rate", hit_value, hit_sub, pal().text);
        let b = stat_tile("Cache in use", usage_value, usage_sub, pal().text);
        let c = stat_tile("Unwritten data", dirty_value, dirty_sub, if dirty > 0 { pal().accent } else { pal().text });
        if content_w >= 860.0 {
            div().flex().gap(px(12.)).child(a).child(b).child(c)
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .child(div().flex().gap(px(12.)).child(a).child(b))
                .child(c)
        }
    }

    fn render_cards(&self, content_w: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        match &self.status {
            Some(status) => {
                let mut cards = Vec::with_capacity(status.volumes.len());
                for (i, vol) in status.volumes.iter().enumerate() {
                    cards.push(self.render_volume_card(i, vol, cx));
                }
                let n = cards.len();
                if n <= 1 {
                    div().flex().gap(px(16.)).items_start().children(cards).into_any_element()
                } else if content_w >= 880.0 {
                    if n == 2 {
                        div().flex().gap(px(16.)).items_start().children(cards).into_any_element()
                    } else {
                        div().grid().grid_cols(2).gap(px(16.)).children(cards).into_any_element()
                    }
                } else {
                    div().grid().grid_cols(1).gap(px(16.)).children(cards).into_any_element()
                }
            }
            None => div().into_any_element(),
        }
    }

    fn render_volume_card(&self, idx: usize, vol: &VolumeStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let accent = accent_for(idx);

        let model = if vol.origin_model.trim().is_empty() { "Hard disk".to_string() } else { vol.origin_model.trim().to_string() };
        let origin_line = if vol.origin_size_bytes > 0 {
            format!(
                "{} \u{00b7} {} \u{00b7} {} used ({:.1}%)",
                model,
                fmt_bytes(vol.origin_size_bytes),
                fmt_bytes(vol.fs_used_bytes),
                util_pct(vol.fs_used_bytes, vol.fs_total_bytes)
            )
        } else {
            model
        };

        let (status_text, status_fg, status_bg, status_border) = if !vol.assembled {
            ("Not assembled", pal().text_2, pal().chip_bg, pal().border)
        } else if vol.mounted_through_cache {
            ("Cache active", pal().green, pal().green_tint, pal().green_border)
        } else {
            ("Assembled \u{00b7} not mounted", pal().accent, pal().accent_tint, pal().accent_border)
        };

        let card = div()
            .id(("volume-card", idx))
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .overflow_hidden();

        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(20.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().size(px(10.)).rounded(px(3.)).bg(rgb(accent)).flex_none())
                                    .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(vol.id.clone()))
                                    .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_3)).child(vol.mount.clone())),
                            )
                            .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child(origin_line)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px(px(12.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(rgb(status_bg))
                            .border_1()
                            .border_color(rgb(status_border))
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(status_fg))
                            .child(status_text),
                    ),
            );

        if vol.assembled {
            body = body.child(self.render_volume_active(idx, vol, accent, cx));
        } else {
            body = body.child(self.render_volume_missing(idx, vol, cx));
        }

        card.child(body)
    }

    fn render_volume_missing(&self, idx: usize, vol: &VolumeStatus, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy.get(idx).and_then(|b| b.clone());
        let is_busy = busy.is_some();
        let direct = if !vol.mount_source.is_empty() { vol.mount_source.clone() } else { format!("/dev/{}", vol.origin_dev) };
        let detail = vol.error.clone().unwrap_or_else(|| "dm device is not present in this boot".to_string());
        let deactivated = !vol.service_enabled;

        let (title, body_text) = if deactivated {
            (
                "Cache deactivated".to_string(),
                format!(
                    "{} is mounted directly from {}. The cache slice is kept, so Activate cache restores the warm cache in under a second.",
                    vol.mount, direct
                ),
            )
        } else {
            (
                "This cache is not running right now".to_string(),
                format!(
                    "{} is mounted directly from {}, so nothing is cached yet. A reboot activates it; Activate now works if nothing is using the mount.",
                    vol.mount, direct
                ),
            )
        };

        let activate_button = primary_button_small(
            ("activate-button", idx),
            if deactivated { "Activate cache" } else { "Activate now" },
            Some(ICON_ZAP),
            !is_busy,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                this.request_activate(idx, cx);
            }),
        );
        let caption = if let Some(label) = &busy {
            label.to_string()
        } else if deactivated {
            "Cached blocks on the SSD are kept, so it starts warm.".to_string()
        } else {
            "If the mount is busy (programs using it), close them first.".to_string()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(12.))
            .bg(rgb(pal().inset))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .p(px(16.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(ICON_POWER, 16., pal().text_2))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(title)),
            )
            .child(div().text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(body_text))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(activate_button)
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_3)).child(caption)),
            )
            .when(!is_busy && self.activate_hint.get(idx).and_then(|h| h.as_ref()).is_some(), |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(pal().text_2))
                                .child("Containers are holding this folder."),
                        )
                        .child(
                            with_focus(div()
                                .id(("stop-blockers-button", idx))
                                .flex_none()
                                .cursor_pointer()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().accent))
                                .hover(|st| st.text_color(rgb(pal().accent_soft)))
                                .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.stop_confirm = Some((idx, StopAction::Activate));
                                    cx.notify();
                                }))
                                .child("Stop containers & activate\u{2026}"), format!("stop-blockers-button-{idx}"), true),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(rgb(pal().text_3))
                            .child("Removing frees its cache slices; the files on the disk stay untouched."),
                    )
                    .when(!is_busy, |d| {
                        d.child(
                            with_focus(div()
                                .id(("remove-disk-button", idx))
                                .flex_none()
                                .cursor_pointer()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().text_2))
                                .hover(|st| st.text_color(rgb(pal().red)))
                                .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.request_remove(idx, cx);
                                }))
                                .child("Remove from cache\u{2026}"), format!("remove-disk-button-{idx}"), true),
                        )
                    }),
            )
            .child(
                div()
                    .font_family(MONO)
                    .text_size(px(13.))
                    .text_color(rgb(pal().text_3))
                    .child(format!("dm-cache status: {detail}")),
            )
    }

    fn render_volume_active(&self, idx: usize, vol: &VolumeStatus, accent: u32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy.get(idx).and_then(|b| b.clone());
        let bench_running_any = self.bench.as_ref().is_some_and(|b| b.run.is_some());
        let bench_running_here = self.bench.as_ref().is_some_and(|b| b.run.is_some() && b.volume_idx == idx);
        let is_busy = busy.is_some() || bench_running_here;
        let confirm = self.confirm_writeback == Some(idx);

        // ---- hero: hit rate + history sparkline
        let reads = vol.read_hits + vol.read_misses;
        let hit_rate = if reads > 0 { vol.read_hits as f64 / reads as f64 * 100.0 } else { 0.0 };
        let hit_big = if reads > 0 { format!("{hit_rate:.1}%") } else { "\u{2014}".to_string() };
        let hit_caption = if reads > 0 {
            format!("{} hits \u{00b7} {} misses", fmt_compact(vol.read_hits), fmt_compact(vol.read_misses))
        } else {
            "No reads recorded yet".to_string()
        };

        let details_open = self.details_open.get(idx).copied().unwrap_or(false);
        let hero = div()
            .flex()
            .items_end()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .min_w(px(0.))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("Read hit rate"))
                    .child(div().font_family(MONO).text_size(px(32.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(hit_big))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(hit_caption)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap(px(4.))
                    .child(sparkline(&self.history[idx], accent, HISTORY_LEN as u64 * self.settings.poll_secs)),
            );

        // ---- metrics grid (4 x 2)
        let metrics = div()
            .grid()
            .grid_cols(4)
            .gap_x(px(12.))
            .gap_y(px(8.))
            .child(metric_cell("Read hits", fmt_num(vol.read_hits), pal().green))
            .child(metric_cell("Read misses", fmt_num(vol.read_misses), pal().text))
            .child(metric_cell("Write hits", fmt_num(vol.write_hits), pal().green))
            .child(metric_cell("Write misses", fmt_num(vol.write_misses), pal().text))
            .child(metric_cell("Promotions", fmt_num(vol.promotions), pal().text_2))
            .child(metric_cell("Demotions", fmt_num(vol.demotions), pal().text_2))
            .child(metric_cell("Dirty blocks", fmt_num(vol.dirty_blocks), if vol.dirty_blocks > 0 { pal().accent } else { pal().text_2 }))
            .child(metric_cell("Block size", format!("{} KB", vol.block_size_kb), pal().text_2));

        // ---- cache slice usage
        let used_pct = util_pct(vol.cache_used_bytes, vol.cache_data_bytes);
        let slice_caption = format!(
            "{} of {} \u{00b7} {:.1}%",
            fmt_bytes(vol.cache_used_bytes),
            fmt_bytes(vol.cache_data_bytes),
            used_pct
        );
        let mut fill = div().flex().h(px(8.)).rounded(px(3.)).bg(rgb(pal().track)).overflow_hidden();
        let grow = (used_pct / 100.0).max(0.0) as f32;
        if grow > 0.0 {
            fill = fill.child(div().h_full().flex_grow(grow).bg(rgb(accent)));
        }
        if 1.0 - grow > 0.0 {
            fill = fill.child(div().h_full().flex_grow(1.0 - grow));
        }
        let usage = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("Cache slice"))
                    .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_2)).child(slice_caption)),
            )
            .child(fill);

        // ---- cache mode control
        let is_wb = vol.mode == "writeback";
        let is_wt = vol.mode == "writethrough";
        let mode_hint = if is_wb {
            "Writes land on the SSD first \u{2014} faster, but unwritten data is lost if the SSD dies."
        } else if is_wt {
            "Writes go to the SSD and the HDD \u{2014} slower writes, safe if the SSD fails."
        } else {
            "Mode is being changed or reported in an unexpected state."
        };

        let wb_tab = mode_tab(
            ("mode-wb", idx),
            "Write-back",
            is_wb,
            is_busy,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                this.request_mode(idx, "writeback", cx);
            }),
        );
        let wt_tab = mode_tab(
            ("mode-wt", idx),
            "Write-through",
            is_wt,
            is_busy,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                this.request_mode(idx, "writethrough", cx);
            }),
        );

        let mut mode_block = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("Cache mode"))
                    .child(div().flex().gap(px(4.)).rounded(px(10.)).bg(rgb(pal().inset)).border_1().border_color(rgb(pal().border_soft)).p(px(4.)).child(wb_tab).child(wt_tab)),
            );

        if confirm {
            mode_block = mode_block.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .bg(rgb(pal().accent_tint))
                    .border_1()
                    .border_color(rgb(pal().accent_border))
                    .px(px(12.))
                    .py(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().accent_text))
                            .child("Turn write-back on? Unwritten data will live only on the SSD until it is flushed; if the SSD fails, recent writes are lost."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(8.))
                            .child(
                                with_focus(div()
                                    .id(("confirm-wb", idx))
                                    .px(px(12.))
                                    .py(px(8.))
                                    .rounded(px(6.))
                                    .bg(rgb(pal().accent))
                                    .text_color(rgb(pal().accent_fg))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(pal().accent_soft)))
                                    .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                        this.request_mode(idx, "writeback", cx);
                                    }))
                                    .child("Enable"), format!("confirm-wb-{idx}"), true),
                            )
                            .child(
                                with_focus(div()
                                    .id(("cancel-wb", idx))
                                    .px(px(12.))
                                    .py(px(8.))
                                    .rounded(px(6.))
                                    .bg(rgba(pal().btn_tint_bg))
                                    .text_color(rgb(pal().text))
                                    .text_size(px(13.))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgba(pal().btn_tint_hover)))
                                    .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                        this.confirm_writeback = None;
                                        cx.notify();
                                    }))
                                    .child("Cancel"), format!("cancel-wb-{idx}"), true),
                            ),
                    ),
            );
        }

        // ---- flush row
        let flush_enabled = vol.dirty_blocks > 0 && !is_busy;
        let flush_button = secondary_button_small(
            ("flush-button", idx),
            "Flush to HDD",
            Some(ICON_DOWNLOAD),
            flush_enabled,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                this.request_flush(idx, cx);
            }),
        );
        let dirty_start = self.busy_dirty_start.get(idx).and_then(|d| *d).unwrap_or(0);
        let flush_progress: Option<(u64, u64, f32)> = if busy.as_deref().is_some_and(|l| l.starts_with("Flushing")) && dirty_start > 0 {
            let done = dirty_start.saturating_sub(vol.dirty_bytes).min(dirty_start);
            Some((vol.dirty_bytes, dirty_start, done as f32 / dirty_start as f32))
        } else {
            None
        };
        let flush_caption = if let Some(label) = &busy {
            match flush_progress {
                Some((left, _, frac)) => {
                    let what = if label.contains("detaching") { "Flushing before detaching\u{2026}" } else { "Flushing\u{2026}" };
                    format!("{what} {} left \u{00b7} {:.0}% written", fmt_bytes(left), frac * 100.0)
                }
                None => label.to_string(),
            }
        } else if vol.dirty_blocks > 0 {
            format!("{} pending", fmt_mb(vol.dirty_bytes))
        } else {
            "Up to date".to_string()
        };
        let bench_button = secondary_button_small(
            ("bench-button", idx),
            "Benchmark",
            Some(ICON_GAUGE),
            !is_busy && !bench_running_any,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                this.open_benchmark(idx, cx);
            }),
        );
        let mut flush_row = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(bench_button)
                    .child(flush_button)
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_3)).child(flush_caption)),
            );
        if let Some((left, start, _)) = flush_progress {
            flush_row = flush_row.child(usage_bar(start.saturating_sub(left), start, accent));
        }

        // ---- footer facts line + Deactivate
        let deactivate_button = secondary_button_small(
            ("deactivate-button", idx),
            "Deactivate",
            Some(ICON_POWER),
            !is_busy && !bench_running_any,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                if this.bench.as_ref().is_some_and(|b| b.run.is_some()) {
                    return;
                }
                if this.settings.confirm_deactivate {
                    this.deactivate_confirm = Some(idx);
                    cx.notify();
                } else {
                    this.request_deactivate(idx, cx);
                }
            }),
        );
        let details_button = secondary_button_small(
            ("details-toggle", idx),
            if details_open { "Hide details" } else { "Details" },
            None,
            true,
            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                if let Some(slot) = this.details_open.get_mut(idx) {
                    *slot = !*slot;
                }
                cx.notify();
            }),
        );
        let facts_text = format!(
            "{} \u{2192} {} \u{00b7} {} blocks \u{00b7} {}",
            vol.origin_dev, vol.dm_name, fmt_num(vol.cache_total_blocks), vol.policy
        );
        let mut details_block = div().flex().flex_col().gap(px(10.));
        if details_open {
            details_block = details_block
                .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)))
                .child(metrics)
                .child(div().text_size(px(13.)).line_height(px(18.)).text_color(rgb(pal().text_3)).child(mode_hint))
                .child(div().text_size(px(12.)).text_color(rgb(pal().text_3)).child(facts_text));
        }

        let footer_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .pt(px(2.))
            .child(details_button)
            .child(deactivate_button);

        let deact_hint = self.deactivate_hint.get(idx).and_then(|h| h.as_ref()).is_some();
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(hero)
            .child(usage)
            .child(mode_block)
            .child(flush_row)
            .child(details_block)
            .child(footer_row)
            .when(!is_busy && deact_hint, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(12.))
                                .text_color(rgb(pal().text_2))
                                .child("Containers are holding this folder."),
                        )
                        .child(
                            with_focus(div()
                                .id(("stop-deact-button", idx))
                                .flex_none()
                                .cursor_pointer()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().accent))
                                .hover(|st| st.text_color(rgb(pal().accent_soft)))
                                .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.stop_confirm = Some((idx, StopAction::Deactivate));
                                    cx.notify();
                                }))
                                .child("Stop containers & deactivate\u{2026}"), format!("stop-deact-button-{idx}"), true),
                        ),
                )
            })
    }

    fn render_benchmark_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(ui) = self.bench.as_ref() else {
            return div().into_any_element();
        };
        let idx = ui.volume_idx;
        let accent = accent_for(idx);
        let vol = self.status.as_ref().and_then(|s| s.volumes.get(idx));
        let vol_name = vol.map(|v| v.id.clone()).unwrap_or_else(|| "?".to_string());
        let mount = vol.map(|v| v.mount.clone()).unwrap_or_default();
        let model = vol.map(|v| v.origin_model.trim().to_string()).unwrap_or_default();
        let cache_bytes = vol.map(|v| v.cache_data_bytes).unwrap_or(0);
        let running = ui.run.is_some();

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().size(px(10.)).rounded(px(3.)).bg(rgb(accent)))
                            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child("Benchmark"))
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(13.))
                                    .text_color(rgb(pal().text_3))
                                    .child(format!("{vol_name} \u{00b7} {mount}")),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(pal().text_2))
                            .child(format!("{model} \u{00b7} {} cache slice", fmt_bytes(cache_bytes))),
                    ),
            )
            .child(
                div()
                    .id("bench-close-x")
                    .flex_none()
                    .size(px(30.))
                    .rounded(px(10.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(pal().surface_2))
                    .border_1()
                    .border_color(rgb(pal().border))
                    .text_size(px(16.))
                    .text_color(rgb(pal().text_2))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(pal().hover_bg)).text_color(rgb(pal().text)))
                    .on_click(cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.close_benchmark(cx);
                    }))
                    .child("\u{00d7}"),
            );

        let desc = div()
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(rgb(pal().text_2))
            .child("Three single-threaded O_DIRECT passes (queue depth 1) on a temporary 512 MiB file at the root of this volume: sequential read, random 4 KiB read and sequential write. Only that file is touched, and it is deleted when the run ends.");

        let mut tabs = div()
            .flex()
            .gap(px(4.))
            .rounded(px(10.))
            .bg(rgb(pal().inset))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .p(px(4.));
        for secs in [3u64, 5, 10] {
            tabs = tabs.child(mode_tab(
                ("bench-dur", secs as usize),
                match secs {
                    3 => "3 s",
                    5 => "5 s",
                    _ => "10 s",
                },
                ui.duration_s == secs,
                running,
                cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.set_bench_duration(secs, cx);
                }),
            ));
        }
        let dur_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("Time per pass"))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Longer passes average out noise; 5 s is enough for a quick check.")),
            )
            .child(tabs);

        let err_box: Option<gpui::Div> = ui.error.as_ref().map(|e| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .rounded(px(10.))
                .bg(rgb(pal().red_tint))
                .border_1()
                .border_color(rgb(pal().red_border))
                .px(px(12.))
                .py(px(12.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(pal().red_text))
                .child(e.clone())
        });

        // ---- body: progress steps, results table, or the start screen
        let state_block: gpui::AnyElement = match &ui.run {
            Some(run) if run.step >= BENCH_DONE => {
                let mut table = div()
                    .flex()
                    .flex_col()
                    .rounded(px(12.))
                    .bg(rgb(pal().inset))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .overflow_hidden();
                let col_head = |t: &'static str| div().text_size(px(12.)).text_color(rgb(pal().text_3)).child(t);
                table = table.child(
                    div()
                        .grid()
                        .grid_cols(3)
                        .gap_x(px(12.))
                        .px(px(16.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(rgb(pal().border_soft))
                        .child(col_head("Test"))
                        .child(col_head("Result"))
                        .child(col_head("Cache during the pass")),
                );
                for (i, ph) in run.phases.iter().enumerate() {
                    let mut row = div().grid().grid_cols(3).gap_x(px(12.)).items_center().px(px(16.)).py(px(12.));
                    if i > 0 {
                        row = row.border_t_1().border_color(rgb(pal().border_soft));
                    }
                    let cache_cell: gpui::AnyElement = match ph.cache {
                        Some((pct, hits, misses)) => div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(if pct >= 60.0 {
                                        pal().green
                                    } else if pct >= 20.0 {
                                        pal().accent
                                    } else {
                                        pal().text_2
                                    }))
                                    .child(format!("{pct:.0}% hit")),
                            )
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(12.))
                                    .text_color(rgb(pal().text_3))
                                    .child(format!("{} hits / {} misses", fmt_num(hits), fmt_num(misses))),
                            )
                            .into_any_element(),
                        None => div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("no cache counters").into_any_element(),
                    };
                    row = row
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().text_2))
                                .child(ph.title),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .font_family(MONO)
                                        .text_size(px(16.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(pal().text))
                                        .child(ph.main.clone()),
                                )
                                .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(ph.detail.clone())),
                        )
                        .child(cache_cell);
                    table = table.child(row);
                }
                let buttons = div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(primary_button(
                        "bench-again",
                        "Run again",
                        Some(ICON_PLAY),
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.start_benchmark(cx);
                        }),
                    ))
                    .child(secondary_button(
                        "bench-done-close",
                        "Close",
                        None,
                        None,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.close_benchmark(cx);
                        }),
                    ));
                div().flex().flex_col().gap(px(12.)).child(table).child(buttons).into_any_element()
            }
            Some(run) => {
                let progress = ((run.step as f32 + 0.5) / BENCH_STEPS.len() as f32).clamp(0.02, 1.0);
                let mut bar = div()
                    .flex()
                    .h(px(6.))
                    .rounded(px(2.))
                    .bg(rgb(pal().track))
                    .overflow_hidden()
                    .child(div().h_full().flex_grow(progress).bg(rgb(accent)));
                if progress < 1.0 {
                    bar = bar.child(div().h_full().flex_grow(1.0 - progress));
                }
                let mut steps = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(px(12.))
                    .bg(rgb(pal().inset))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .p(px(16.));
                for (i, label) in BENCH_STEPS.iter().enumerate() {
                    let is_done = i < run.step;
                    let is_current = i == run.step;
                    let marker = div()
                        .flex_none()
                        .size(px(18.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(is_done, |d| {
                            d.bg(rgb(pal().green))
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal().on_solid))
                                .child("\u{2713}")
                        })
                        .when(is_current, |d| d.bg(rgb(accent)).child(div().size(px(6.)).rounded(px(2.)).bg(rgb(pal().on_solid))))
                        .when(!is_done && !is_current, |d| d.bg(rgb(pal().track)).border_1().border_color(rgb(pal().border)));
                    let info = if is_done {
                        run.phases.get(i.saturating_sub(1)).map(|p| p.main.clone()).unwrap_or_default()
                    } else if is_current {
                        "running\u{2026}".to_string()
                    } else {
                        String::new()
                    };
                    steps = steps.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(marker)
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(px(14.))
                                    .font_weight(if is_current { FontWeight::MEDIUM } else { FontWeight::NORMAL })
                                    .text_color(rgb(if is_done || is_current { pal().text } else { pal().text_3 }))
                                    .child(*label),
                            )
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(13.))
                                    .text_color(rgb(if is_current { accent } else { pal().text_2 }))
                                    .child(info),
                            ),
                    );
                }
                let footer_row = div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(pal().text_3))
                            .child(format!("Step {} of {}", run.step + 1, BENCH_STEPS.len())),
                    )
                    .child(secondary_button(
                        "bench-cancel",
                        "Cancel",
                        None,
                        None,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.close_benchmark(cx);
                        }),
                    ));
                div().flex().flex_col().gap(px(12.)).child(bar).child(steps).child(footer_row).into_any_element()
            }
            None => {
                let secs = ui.duration_s;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(primary_button(
                                "bench-run",
                                "Run benchmark",
                                Some(ICON_PLAY),
                                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.start_benchmark(cx);
                                }),
                            ))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(rgb(pal().text_3))
                                    .child(format!("Takes about {} s \u{00b7} {} s per pass \u{00b7} 512 MiB test file", secs * 3 + 6, secs)),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(pal().text_3))
                            .child("The 'Cache during the pass' column shows whether those numbers came from the SSD cache or the HDD."),
                    )
                    .into_any_element()
            }
        };

        // ---- earlier runs this session
        let history_block: Option<gpui::Div> = match self.bench_history.get(idx) {
            Some(h) if !h.is_empty() => {
                let mut list = div().flex().flex_col().gap(px(8.));
                for entry in h.iter().take(3) {
                    let parts: Vec<String> = entry
                        .phases
                        .iter()
                        .map(|p| format!("{} {}", short_bench_title(p.title), p.main))
                        .collect();
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(12.))
                                    .text_color(rgb(pal().text_3))
                                    .child(format!("{} \u{00b7} {} s per pass", entry.when, entry.duration_s)),
                            )
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(13.))
                                    .text_color(rgb(pal().text_2))
                                    .child(parts.join("  \u{00b7}  ")),
                            ),
                    );
                }
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pt(px(2.))
                        .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Earlier runs this session"))
                        .child(list),
                )
            }
            _ => None,
        };

        let past_block: Option<gpui::Div> = {
            let recs: Vec<&BenchRecord> = self.bench_records.iter().filter(|r| r.volume == vol_name).take(5).collect();
            if recs.is_empty() {
                None
            } else {
                let mut list = div().flex().flex_col().gap(px(8.));
                for (i, r) in recs.iter().enumerate() {
                    let older = recs.get(i + 1);
                    let line = format!(
                        "Seq read {:.1} MB/s \u{00b7} 4K {:.0} IOPS \u{00b7} Seq write {:.1} MB/s",
                        r.seq_read_mbs, r.rand_read_iops, r.seq_write_mbs
                    );
                    let delta = older.map(|p| {
                        let fmt = |cur: f64, old: f64| {
                            if old > 0.0 {
                                let pct = (cur - old) / old * 100.0;
                                format!("{}{:.0}%", if pct >= 0.0 { "+" } else { "\u{2212}" }, pct.abs())
                            } else {
                                "\u{2014}".to_string()
                            }
                        };
                        format!(
                            "vs older run: seq read {} \u{00b7} 4K {} \u{00b7} write {}",
                            fmt(r.seq_read_mbs, p.seq_read_mbs),
                            fmt(r.rand_read_iops, p.rand_read_iops),
                            fmt(r.seq_write_mbs, p.seq_write_mbs)
                        )
                    });
                    list = list.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(div().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_3)).child(format!("{} \u{00b7} {} s", r.at, r.duration_s)))
                                    .child(
                                        div()
                                            .font_family(MONO)
                                            .text_size(px(12.))
                                            .px(px(6.))
                                            .py(px(1.))
                                            .rounded(px(4.))
                                            .bg(rgb(pal().surface_2))
                                            .border_1()
                                            .border_color(rgb(pal().border))
                                            .text_color(rgb(pal().text_2))
                                            .child(r.mode.clone()),
                                    )
                                    .child(div().flex_1().min_w(px(0.)).font_family(MONO).text_size(px(12.)).line_height(px(18.)).text_color(rgb(pal().text_2)).child(line)),
                            )
                            .when(delta.is_some(), |d| d.child(div().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_3)).child(delta.unwrap()))),
                    );
                }
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .pt(px(2.))
                        .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Saved runs (newest first)"))
                        .child(list),
                )
            }
        };

        let footer_note = div()
            .text_size(px(12.))
            .text_color(rgb(pal().text_3))
            .child(format!("Test file: {mount}/.tcache-bench.tmp \u{00b7} removed after the run \u{00b7} runs are saved to ~/.config/tcache/benchmarks.json"));

        let dialog = div()
            .w(px(720.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(24.))
            .occlude()
            .child(header)
            .child(desc)
            .child(dur_row)
            .when(err_box.is_some(), |d| d.child(err_box.unwrap()))
            .child(state_block)
            .when(history_block.is_some(), |d| d.child(history_block.unwrap()))
            .when(past_block.is_some(), |d| d.child(past_block.unwrap()))
            .child(footer_note);

        div()
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w_full()
            .h_full()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(pal().overlay))
            .child(dialog)
            .into_any_element()
    }

    fn render_disks_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(err) = &self.disks_error {
            if self.disks.is_none() {
                return div()
                    .rounded(px(10.))
                    .bg(rgb(pal().red_tint))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .text_color(rgb(pal().red_text))
                    .child(format!("Could not read disks: {err}"))
                    .into_any_element();
            }
        }
        let Some(report) = &self.disks else {
            return div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Reading disks\u{2026}").into_any_element();
        };
        let mut col = div().flex().flex_col().gap(px(12.)).w_full();
        if let Some(hint_id) = self.unmount_hint.clone() {
            let idx = self.status.as_ref().and_then(|s| s.volumes.iter().position(|v| v.id == hint_id));
            if let Some(idx) = idx {
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(10.))
                        .bg(rgb(pal().accent_tint))
                        .border_1()
                        .border_color(rgb(pal().accent_border))
                        .px(px(14.))
                        .py(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_size(px(13.))
                                .text_color(rgb(pal().accent_text))
                                .child(format!("Containers are using the folder for {hint_id}; stop them to unmount it.")),
                        )
                        .child(quiet_button(
                            "unmount-hint-stop",
                            "Stop containers & unmount\u{2026}",
                            self.mount_busy.is_none(),
                            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.stop_confirm = Some((idx, StopAction::Unmount));
                                cx.notify();
                            }),
                        ))
                        .child(quiet_button(
                            "unmount-hint-dismiss",
                            "Dismiss",
                            true,
                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.unmount_hint = None;
                                cx.notify();
                            }),
                        )),
                );
            }
        }
        col = col.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(rgb(pal().text_3))
                .child(format!(
                    "{} disks \u{00b7} {} free on the cache drive for new cache slices{}",
                    report.disks.len(),
                    fmt_bytes(report.cache_free_bytes),
                    if self.disks_loading || self.mount_busy.is_some() { " \u{00b7} updating\u{2026}" } else { "" }
                )),
        );
        let mut part_i = 0usize;
        for d in &report.disks {
            let (role_fg, role_bg, role_bd, icon_fg, icon_bg, role_label) = match d.role.as_str() {
                "cache" => (pal().accent, pal().accent_tint, pal().accent_border, pal().accent, pal().accent_tint, "Cache drive"),
                "system" => (pal().text_2, pal().surface_2, pal().border, pal().text_2, pal().surface_2, "System disk"),
                _ => (pal().teal, pal().teal_tint, pal().teal_border, pal().teal, pal().teal_tint, "Data disk"),
            };
            let smart_bad = d.reallocated_sectors + d.pending_sectors + d.uncorrectable_sectors + d.media_errors > 0;
            let health_color = match d.health.as_str() {
                "passed" if smart_bad => pal().accent,
                "passed" => pal().green,
                "failed" => pal().red,
                _ => pal().text_3,
            };
            let mut health_line = d.health_detail.clone();
            if let Some(t) = d.temperature_c {
                health_line.push_str(&format!(" \u{00b7} {t} \u{00b0}C"));
            }
            if let Some(p) = d.power_on_hours {
                health_line.push_str(&format!(" \u{00b7} {} h power-on", fmt_num(p)));
            }
            if d.role == "cache" {
                health_line.push_str(&format!(" \u{00b7} {} free for new slices", fmt_bytes(report.cache_free_bytes)));
            }
            let mut meta = format!("{} \u{00b7} {} \u{00b7} {}", d.path, fmt_bytes(d.size_bytes), d.kind);
            if !d.serial.is_empty() {
                meta.push_str(&format!(" \u{00b7} {}", d.serial));
            }

            let mut card = div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .rounded(px(16.))
                .bg(rgb(pal().surface))
                .border_1()
                .border_color(rgb(pal().border_soft))
                .px(px(20.))
                .py(px(16.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_none()
                                .size(px(36.))
                                .rounded(px(10.))
                                .bg(rgb(icon_bg))
                                .border_1()
                                .border_color(rgb(role_bd))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(ICON_HDD, 18., icon_fg)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(d.model.clone()))
                                .child(div().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_2)).child(meta)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(rgb(role_bd))
                                .bg(rgb(role_bg))
                                .px(px(8.))
                                .py(px(3.))
                                .text_size(px(12.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(role_fg))
                                .child(role_label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(health_color)))
                        .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child(health_line)),
                );

            if d.partitions.is_empty() {
                card = card
                    .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("No partitions \u{2014} the whole disk is unallocated."));
            } else {
                let mut rows = div().flex().flex_col().gap(px(10.)).pt(px(2.));
                for p in &d.partitions {
                    let bind_i = part_i;
                    part_i += 1;
                    let total = p.used_bytes + p.free_bytes;
                    let right_text = if total > 0 {
                        format!("{} free \u{00b7} {:.0}% used", fmt_bytes(p.free_bytes), util_pct(p.used_bytes, total))
                    } else {
                        fmt_bytes(p.size_bytes)
                    };
                    let can_mount = p.role == "cached" && !p.volume.is_empty() && !p.fs.is_empty();
                    let mounted = !p.mount.is_empty();
                    let bar_color = match p.role.as_str() {
                        "cached" | "data" => pal().teal,
                        "system" => pal().text_3,
                        _ => pal().accent,
                    };
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().flex_none().font_family(MONO).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(p.path.clone()))
                                .when(!p.fs.is_empty(), |r| {
                                    r.child(
                                        div()
                                            .flex_none()
                                            .font_family(MONO)
                                            .text_size(px(12.))
                                            .px(px(6.))
                                            .py(px(2.))
                                            .rounded(px(4.))
                                            .bg(rgb(pal().surface_2))
                                            .border_1()
                                            .border_color(rgb(pal().border))
                                            .text_color(rgb(pal().text_2))
                                            .child(p.fs.clone()),
                                    )
                                })
                                .when(!p.label.is_empty(), |r| r.child(div().flex_none().text_size(px(13.)).text_color(rgb(pal().text_2)).child(p.label.clone())))
                                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_3)).text_ellipsis().whitespace_nowrap().child(p.detail.clone()))
                                .child(div().flex_none().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_2)).child(right_text))
                                .when(can_mount, |r| {
                                    let vol_id = p.volume.clone();
                                    let mount = !mounted;
                                    r.child(secondary_button_small(
                                        ("mount-action", bind_i),
                                        if mounted { "Unmount" } else { "Mount" },
                                        None,
                                        self.mount_busy.is_none(),
                                        cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                            this.request_mount_action(vol_id.clone(), mount, cx);
                                        }),
                                    ))
                                }),
                        );
                    if total > 0 {
                        row = row.child(usage_bar(p.used_bytes, total, bar_color));
                    }
                    rows = rows.child(row);
                }
                card = card
                    .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)))
                    .child(rows);
            }
            col = col.child(card);
        }
        col.into_any_element()
    }

    fn render_stop_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some((idx, action)) = self.stop_confirm else {
            return div().into_any_element();
        };
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return div().into_any_element();
        };
        let busy = self.busy.get(idx).and_then(|b| b.as_ref()).is_some();
        let (doing, confirm_label, other_note, title) = match action {
            StopAction::Deactivate => (
                "The cache is then deactivated: pending writes are flushed to the hard disk and the folder is mounted directly again.",
                "Stop & deactivate",
                "Other programs using files in this folder are not stopped: if there are any, the deactivation stops and names them.",
                format!("Stop containers and deactivate {}?", vol.id),
            ),
            StopAction::Activate => (
                "The cache is then switched back on and the folder is mounted through it again.",
                "Stop & activate",
                "Other programs using files in this folder are not stopped: if there are any, the activation stops and names them.",
                format!("Stop containers and activate {}?", vol.id),
            ),
            StopAction::Unmount => (
                "The folder is then unmounted after pending writes are flushed to the hard disk. The cache stays active; Mount brings the folder back.",
                "Stop & unmount",
                "Other programs using files in this folder are not stopped: if there are any, the unmount stops and names them.",
                format!("Stop containers and unmount {}?", vol.id),
            ),
        };
        let bullet = |t: String| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(div().flex_none().mt(px(7.)).size(px(5.)).rounded(px(2.)).bg(rgb(pal().text_3)))
                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(t))
        };
        let dialog = div()
            .w(px(540.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(24.))
            .occlude()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(36.))
                                    .rounded(px(10.))
                                    .bg(rgb(pal().accent_tint))
                                    .border_1()
                                    .border_color(rgb(pal().accent_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(ICON_ZAP, 18., pal().accent)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal().text))
                                            .child(title.clone()),
                                    )
                                    .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_3)).child(vol.mount.clone())),
                            ),
                    )
                    .child(close_x_button(
                        "stop-x",
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            if this.busy.iter().all(|b| b.is_none()) {
                                this.stop_confirm = None;
                                cx.notify();
                            }
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(bullet(format!("Docker and Podman containers with mounts under {} are stopped with docker/podman stop.", vol.mount)))
                    .child(bullet(format!("{doing} ({})", vol.id)))
                    .child(bullet("Stopped containers are not restarted automatically \u{2014} start them again afterwards.".to_string())),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(rgb(pal().accent_text))
                    .child(other_note),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(secondary_button(
                        "stop-cancel",
                        "Cancel",
                        None,
                        None,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            if this.busy.iter().all(|b| b.is_none()) {
                                this.stop_confirm = None;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(primary_button_enabled(
                        "stop-confirm",
                        confirm_label,
                        None,
                        !busy,
                        cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.confirm_stop(idx, action, cx);
                        }),
                    )),
            );
        overlay(dialog).into_any_element()
    }

    fn render_remove_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(idx) = self.remove_confirm else {
            return div().into_any_element();
        };
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return div().into_any_element();
        };
        if vol.assembled {
            return div().into_any_element();
        }
        let busy = self.busy.get(idx).and_then(|b| b.as_ref()).is_some();
        let bullet = |t: String| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(div().flex_none().mt(px(7.)).size(px(5.)).rounded(px(2.)).bg(rgb(pal().text_3)))
                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(t))
        };
        let dialog = div()
            .w(px(540.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(24.))
            .occlude()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(36.))
                                    .rounded(px(10.))
                                    .bg(rgb(pal().red_tint))
                                    .border_1()
                                    .border_color(rgb(pal().red_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(ICON_HDD, 18., pal().red)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal().text))
                                            .child(format!("Remove {} from the cache?", vol.id)),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO)
                                            .text_size(px(13.))
                                            .text_color(rgb(pal().text_3))
                                            .child(format!("{} \u{00b7} {}", vol.mount, vol.origin_dev)),
                                    ),
                            ),
                    )
                    .child(close_x_button(
                        "remove-x",
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            if this.busy.iter().all(|b| b.is_none()) {
                                this.remove_confirm = None;
                                cx.notify();
                            }
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(bullet("The cache slices (metadata + cache data) reserved for this disk are deleted and freed for other disks.".to_string()))
                    .child(bullet(format!("The hard disk itself and every file on it stay untouched; it keeps mounting as a plain disk at {}.", vol.mount)))
                    .child(bullet("Its cache boot entry and registry entry are removed. You can add the disk again later with Add disk.".to_string())),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(rgb(pal().accent_text))
                    .child(format!(
                        "The cache for {} is not running right now, so nothing pending can be lost. This removes the cache setup only; it cannot be undone without adding the disk again.",
                        vol.id
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(secondary_button(
                        "remove-cancel",
                        "Cancel",
                        None,
                        None,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            if this.busy.iter().all(|b| b.is_none()) {
                                this.remove_confirm = None;
                                cx.notify();
                            }
                        }),
                    ))
                    .child(danger_button(
                        "remove-confirm",
                        "Remove from cache",
                        !busy,
                        cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.confirm_remove(idx, cx);
                        }),
                    )),
            );
        overlay(dialog).into_any_element()
    }

    fn render_health_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some(err) = &self.check_error {
            if self.check.is_none() {
                return div()
                    .rounded(px(10.))
                    .bg(rgb(pal().red_tint))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .text_color(rgb(pal().red_text))
                    .child(format!("Could not run the checks: {err}"))
                    .into_any_element();
            }
        }
        let Some(rep) = &self.check else {
            return div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Running checks\u{2026}").into_any_element();
        };
        let summary_color = if rep.fail > 0 {
            pal().red
        } else if rep.warn > 0 {
            pal().accent
        } else {
            pal().green
        };
        let summary = if rep.fail == 0 && rep.warn == 0 {
            "All checks passed".to_string()
        } else {
            format!(
                "{} ok \u{00b7} {} warning{} \u{00b7} {} failed{}",
                rep.ok,
                rep.warn,
                if rep.warn == 1 { "" } else { "s" },
                rep.fail,
                if rep.fail == 1 { "" } else { "s" }
            )
        };
        let mut rows = div().flex().flex_col();
        for (i, it) in rep.items.iter().enumerate() {
            let (fg, bg, bd, label) = match it.status.as_str() {
                "ok" => (pal().green, pal().green_tint, pal().green_border, "OK"),
                "fail" => (pal().red, pal().red_tint, pal().red_border, "FAIL"),
                "run" => (pal().text_2, pal().surface_2, pal().border, "RUN"),
                _ => (pal().accent_text, pal().accent_tint, pal().accent_border, "WARN"),
            };
            let starting = self.smart_starting.as_deref() == Some(it.device.as_str());
            let dev = it.device.clone();
            rows = rows.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.))
                    .py(px(10.))
                    .when(i > 0, |d| d.border_t_1().border_color(rgb(pal().border_soft)))
                    .child(
                        div()
                            .flex_none()
                            .w(px(52.))
                            .flex()
                            .justify_center()
                            .rounded(px(6.))
                            .bg(rgb(bg))
                            .border_1()
                            .border_color(rgb(bd))
                            .py(px(2.))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(fg))
                            .child(label),
                    )
                    .child(div().flex_none().w(px(250.)).text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(it.name.clone()))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(19.)).text_color(rgb(pal().text_2)).child(it.detail.clone()))
                    .when(!it.device.is_empty(), |d| {
                        d.child(
                            div().flex_none().ml(px(8.)).child(secondary_button_small(
                                ("smart-test", i),
                                if starting { "Starting\u{2026}" } else { "Run long test" },
                                None,
                                self.smart_starting.is_none() && it.status != "run",
                                cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.start_smart_test(dev.clone(), cx);
                                }),
                            )),
                        )
                    }),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_none().size(px(8.)).rounded(px(3.)).bg(rgb(summary_color)))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(summary_color)).child(summary))
                    .when(self.check_loading, |d| d.child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("checking\u{2026}")))
                    .when(self.check_error.is_some(), |d| d.child(div().text_size(px(12.)).text_color(rgb(pal().text_3)).child("last refresh failed")))
                    .child(div().flex_1())
                    .child(div().text_size(px(12.)).text_color(rgb(pal().text_3)).child("Re-checked every 30 s and on Refresh (R)"))
                    .child(secondary_button_small(
                        ("health-copy", 0),
                        "Copy diagnostics",
                        None,
                        true,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            let (text, len) = this.diagnostics_json();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.show_toast(
                                format!(
                                    "Diagnostics copied to clipboard ({} KiB of JSON: version, settings, status, checks, disks, saved benchmarks).",
                                    (len + 1023) / 1024
                                ),
                                ToastKind::Ok,
                                cx,
                            );
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(16.))
                    .bg(rgb(pal().surface))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .px(px(20.))
                    .py(px(6.))
                    .child(rows),
            )
            .into_any_element()
    }

    fn render_settings_page(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let accent = pal().accent;
        let s = self.settings.clone();

        // ---- appearance: theme + accent
        let current_theme = s.theme;
        let mut theme_tabs = div()
            .flex()
            .gap(px(4.))
            .rounded(px(10.))
            .bg(rgb(pal().inset))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .p(px(4.));
        for (mode, label) in [(ThemeMode::System, "Follow system"), (ThemeMode::Light, "Light"), (ThemeMode::Dark, "Dark")] {
            theme_tabs = theme_tabs.child(mode_tab(
                (
                    "set-theme",
                    match mode {
                        ThemeMode::System => 0,
                        ThemeMode::Light => 1,
                        ThemeMode::Dark => 2,
                    },
                ),
                label,
                current_theme == mode,
                false,
                cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.set_theme(mode, cx);
                }),
            ));
        }
        let mut swatches = div().flex().items_center().gap(px(8.));
        for choice in AccentChoice::ALL {
            let color = if pal().is_light { choice.light().0 } else { choice.dark().0 };
            let selected = s.accent == choice;
            let mut sw = div()
                .id(("set-accent", choice as usize))
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .bg(rgb(color))
                .border_1()
                .border_color(rgb(if selected { pal().text } else { pal().border }))
                .cursor_pointer()
                .hover(|st| st.border_color(rgb(pal().text_2)))
                .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.set_accent(choice, cx);
                }));
            if selected {
                sw = sw.child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(if pal().is_light { 0xffffff } else { choice.dark().3 }))
                        .child("\u{2713}"),
                );
            }
            swatches = swatches.child(with_focus(sw, format!("set-accent-{}", choice as usize), true));
        }
        let appearance_body = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().text_2))
                            .child(format!(
                                "Theme \u{2014} Follow system follows the desktop's colour preference (currently {}). Changes apply at once.",
                                if system_prefers_dark() { "dark" } else { "light" }
                            )),
                    )
                    .child(theme_tabs),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().text_2))
                            .child(format!(
                                "Accent colour \u{2014} used for buttons, highlights and charts. Selected: {}.",
                                s.accent.label()
                            )),
                    )
                    .child(swatches),
            );

        // ---- refresh interval
        let mut poll_tabs = div()
            .flex()
            .gap(px(4.))
            .rounded(px(10.))
            .bg(rgb(pal().inset))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .p(px(4.));
        for secs in [1u64, 2, 5, 10] {
            poll_tabs = poll_tabs.child(mode_tab(
                ("set-poll", secs as usize),
                match secs {
                    1 => "1 s",
                    2 => "2 s",
                    5 => "5 s",
                    _ => "10 s",
                },
                s.poll_secs == secs,
                false,
                cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.set_poll_secs(secs, cx);
                }),
            ));
        }
        let refresh_body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().text_2))
                            .child(format!(
                                "Sparkline window: {} s ({} samples of the read-hit rate)",
                                HISTORY_LEN as u64 * s.poll_secs,
                                HISTORY_LEN
                            )),
                    )
                    .child(poll_tabs),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(pal().text_3))
                    .child("How often the dashboard asks the helper for new counter snapshots. The sidebar live status, footer and sparkline captions follow this value; the change takes effect at the next tick."),
            );

        // ---- benchmark default pass length
        let mut bench_tabs = div()
            .flex()
            .gap(px(4.))
            .rounded(px(10.))
            .bg(rgb(pal().inset))
            .border_1()
            .border_color(rgb(pal().border_soft))
            .p(px(4.));
        for secs in [3u64, 5, 10] {
            bench_tabs = bench_tabs.child(mode_tab(
                ("set-bench", secs as usize),
                match secs {
                    3 => "3 s",
                    5 => "5 s",
                    _ => "10 s",
                },
                s.bench_secs == secs,
                false,
                cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.set_bench_secs(secs, cx);
                }),
            ));
        }
        let bench_body = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(pal().text_2))
                    .child("Length of each benchmark pass when the dialog opens. Still changeable for a single run inside the dialog."),
            )
            .child(bench_tabs);

        // ---- safety confirmations
        let toggles = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(toggle_row(
                "set-confirm-wb",
                "Ask before turning write-back on",
                "Write-back keeps unwritten blocks only on the SSD until they are flushed. When off, Write-back is applied immediately.",
                s.confirm_writeback,
                accent,
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.toggle_confirm_writeback(cx);
                }),
            ))
            .child(toggle_row(
                "set-confirm-deact",
                "Ask before deactivating a cache",
                "Deactivation flushes dirty blocks, briefly unmounts the volume and detaches it. When off, Deactivate runs straight away with its progress shown on the card.",
                s.confirm_deactivate,
                accent,
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.toggle_confirm_deactivate(cx);
                }),
            ));

        // ---- storage row
        let storage_body = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(12.))
                            .text_color(rgb(pal().text_2))
                            .child(settings_path().display().to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().text_3))
                            .child("Plain JSON on your user account. Root-side cache configuration (units, fstab, helper) is not touched by settings."),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(pal().text_3))
                            .child(format!("TCache v{APP_VERSION} \u{00b7} install or update with install.sh in the project folder.")),
                    ),
            )
            .child(secondary_button(
                "settings-reset",
                "Reset defaults",
                None,
                Some(ICON_REFRESH),
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.reset_settings(cx);
                }),
            ));

        let err_box: Option<gpui::Div> = self.settings_error.as_ref().map(|e| {
            div()
                .rounded(px(10.))
                .bg(rgb(pal().red_tint))
                .border_1()
                .border_color(rgb(pal().red_border))
                .px(px(12.))
                .py(px(12.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(rgb(pal().red_text))
                .child(format!("Settings could not be saved: {e}"))
        });

        let mut shortcuts_body = div().flex().flex_col().gap(px(6.));
        for (i, def) in SHORTCUTS.iter().enumerate() {
            let stroke = self.shortcut_stroke(def.key);
            let capturing = self.capture_shortcut == Some(def.key);
            let key_label = if capturing { "Press a key\u{2026}".to_string() } else { pretty_shortcut(&stroke) };
            let action_key = def.key;
            let mut key_btn = div()
                .id(("shortcut-key", i))
                .flex_none()
                .min_w(px(118.))
                .flex()
                .justify_center()
                .cursor_pointer()
                .font_family(MONO)
                .text_size(px(12.))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .bg(rgb(if capturing { pal().accent_tint } else { pal().inset }))
                .border_1()
                .border_color(rgb(if capturing { pal().accent } else { pal().border_soft }))
                .text_color(rgb(if capturing { pal().accent_text } else { pal().text_2 }))
                .hover(|st| st.border_color(rgb(pal().accent)))
                .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.capture_shortcut = if this.capture_shortcut == Some(action_key) { None } else { Some(action_key) };
                    cx.notify();
                }))
                .child(key_label);
            key_btn = with_focus(key_btn, format!("shortcut-key-{i}"), true);
            shortcuts_body = shortcuts_body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_2)).child(def.label))
                    .child(key_btn),
            );
        }
        shortcuts_body = shortcuts_body.child(
            div()
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(rgb(pal().text_3))
                .child("Click a shortcut and press the new key combination. If another action already uses it, the two swap. Click the shortcut again to cancel. Tab / Shift+Tab are fixed for moving focus; Reset defaults restores all shortcuts."),
        );
        let divider = || div().h(px(1.)).w_full().bg(rgb(pal().border_soft));

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(settings_section(
                        "Appearance",
                        "Light or dark theme and the accent colour for the whole app.",
                        appearance_body,
                    ))
                    .child(divider())
                    .child(settings_section(
                        "Refresh",
                        "How often the dashboard updates its dm-cache counters.",
                        refresh_body,
                    ))
                    .child(divider())
                    .child(settings_section(
                        "Benchmark default",
                        "Starting value for the Benchmark dialog.",
                        bench_body,
                    ))
                    .child(divider())
                    .child(settings_section(
                        "Confirmation prompts",
                        "Inline confirmations before actions with a trade-off. Click a row to toggle it.",
                        toggles,
                    ))
                    .child(divider())
                    .child(settings_section(
                        "Keyboard shortcuts",
                        "Click a shortcut, then press the key combination that should replace it.",
                        shortcuts_body,
                    ))
                    .child(divider())
                    .child(settings_section(
                        "Stored settings",
                        "Changes are written immediately and survive restarts.",
                        storage_body,
                    ))
                    .when(err_box.is_some(), |d| d.child(err_box.unwrap()));

        body.into_any_element()
    }

    fn render_add_disk_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(ui) = self.add_disk.as_ref() else {
            return div().into_any_element();
        };
        let accent = pal().accent;

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .size(px(36.))
                            .rounded(px(10.))
                            .bg(rgb(pal().accent_tint))
                            .border_1()
                            .border_color(rgb(pal().accent_border))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(ICON_PLUS, 18., pal().accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(pal().text))
                                    .child("Add a disk to the cache"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(rgb(pal().text_2))
                                    .child("Pick a partition of a connected HDD or SSD \u{2014} it keeps its filesystem and gets its own cache slice."),
                            ),
                    ),
            )
            .child(close_x_button(
                "add-disk-x",
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    this.close_add_disk(cx);
                }),
            ));

        // ---- Cache space line + rescan
        let choices = ui.choices.as_ref();
        let free_bytes = choices.map(|c| c.cache_free_bytes).unwrap_or(0);
        let total_bytes = choices.map(|c| c.cache_total_bytes).unwrap_or(0);
        let cache_bytes = choices.map(|c| c.cache_data_bytes).unwrap_or(0);
        let space_ok = free_bytes >= 128 * 1024 * 1024 + 1024 * 1024 * 1024 + 32 * 1024 * 1024;
        let space_text = match choices {
            Some(_) => format!(
                "Cache drive: {} assigned of {} \u{00b7} {} free (largest gap)",
                fmt_bytes(cache_bytes),
                fmt_bytes(total_bytes),
                fmt_bytes(free_bytes)
            ),
            None => "Checking cache drive free space\u{2026}".to_string(),
        };
        let space_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(ICON_GAUGE, 16., if space_ok { pal().green } else { pal().accent }))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(13.))
                            .text_color(rgb(if space_ok { pal().text_2 } else { pal().accent }))
                            .child(space_text),
                    ),
            )
            .child(secondary_button(
                "add-rescan",
                "Rescan",
                None,
                Some(ICON_REFRESH),
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    if let Some(ui) = this.add_disk.as_mut() {
                        if ui.busy {
                            return;
                        }
                        ui.loading = true;
                        ui.error = None;
                    }
                    this.fetch_choices(cx);
                    cx.notify();
                }),
            ));

        // ---- list of disks
        let mut list = div().id("add-disk-list").flex().flex_col().gap(px(8.)).max_h(px(300.)).overflow_y_scroll();
        let mut any_selectable = false;
        if let Some(c) = choices {
            if c.items.is_empty() {
                list = list.child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("No block devices were found besides the cache drive itself."));
            }
            for (row_i, item) in c.items.iter().enumerate() {
                let selectable = (item.state == "available" || item.state == "needs_unmount") && !ui.busy;
                if selectable {
                    any_selectable = true;
                }
                let selected = ui.selected.as_deref() == Some(item.dev.as_str());
                let (state_label, state_fg, state_bg, state_border) = match item.state.as_str() {
                    "available" => ("Available", pal().green, pal().green_tint, pal().green_border),
                    "needs_unmount" => ("Will unmount", pal().accent, pal().accent_tint, pal().accent_border),
                    "cached" => ("Cached", pal().teal, pal().teal_tint, pal().teal_border),
                    "system" => ("System disk", pal().text_2, pal().chip_bg, pal().border),
                    _ => ("Not eligible", pal().text_2, pal().chip_bg, pal().border),
                };
                let radio_outer = div()
                    .flex_none()
                    .size(px(16.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(rgb(if selected { accent } else if selectable { pal().text_3 } else { pal().border }))
                    .when(selected, |d| d.child(div().size(px(8.)).rounded(px(3.)).bg(rgb(accent))));

                let mut row = div()
                    .id(("disk-row", row_i))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .bg(rgb(if selected { if accent == pal().accent { pal().accent_tint } else { pal().teal_tint } } else { pal().inset }))
                    .border_1()
                    .border_color(rgb(if selected { pal().accent_border } else { pal().border_soft }))
                    .px(px(12.))
                    .py(px(12.))
                    .child(radio_outer)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .font_family(MONO)
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(if selectable || selected { pal().text } else { pal().text_2 }))
                                            .child(item.path.clone()),
                                    )
                                    .when(!item.fs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .font_family(MONO)
                                                .text_size(px(12.))
                                                .px(px(8.))
                                                .py(px(2.))
                                                .rounded(px(5.))
                                                .bg(rgb(pal().surface_2))
                                                .border_1()
                                                .border_color(rgb(pal().border))
                                                .text_color(rgb(pal().text_2))
                                                .child(item.fs.clone()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .text_size(px(13.))
                                            .text_color(rgb(pal().text_3))
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(item.model.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(18.))
                                    .text_color(rgb(pal().text_3))
                                    .child(item.detail.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(13.))
                                    .text_color(rgb(if selectable || selected { pal().text } else { pal().text_2 }))
                                    .child(fmt_bytes(item.size_bytes)),
                            )
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(6.))
                                    .bg(rgb(state_bg))
                                    .border_1()
                                    .border_color(rgb(state_border))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(state_fg))
                                    .child(state_label),
                            ),
                    );
                if selectable {
                    let dev = item.dev.clone();
                    row = row
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(pal().surface_2)).border_color(rgb(pal().hover_border)))
                        .on_click(cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.select_disk(dev.clone(), cx);
                        }));
                } else {
                    row = row.opacity(0.72);
                }
                list = list.child(with_focus(row, format!("disk-row-{row_i}"), selectable));
            }
        } else if ui.loading {
            list = list.child(div().py(px(12.)).text_size(px(13.)).text_color(rgb(pal().text_2)).child("Scanning disks\u{2026}"));
        }

        // ---- hints / errors
        let mut notes: Vec<gpui::AnyElement> = Vec::new();
        if let Some(err) = &ui.error {
            notes.push(
                div()
                    .rounded(px(10.))
                    .bg(rgb(pal().red_tint))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .px(px(12.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(pal().red_text))
                    .child(format!("Could not scan disks: {err}"))
                    .into_any_element(),
            );
        }
        if let Some(err) = &ui.action_error {
            notes.push(
                div()
                    .rounded(px(10.))
                    .bg(rgb(pal().red_tint))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .px(px(12.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(pal().red_text))
                    .child(err.clone())
                    .into_any_element(),
            );
        }
        if choices.is_some() && !ui.loading && !any_selectable && ui.action_error.is_none() {
            notes.push(
                div()
                    .rounded(px(10.))
                    .bg(rgb(pal().inset))
                    .border_1()
                    .border_color(rgb(pal().border_soft))
                    .px(px(12.))
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child("No disk can be added right now"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(pal().text_2))
                            .child(if space_ok {
                                "Connect a new HDD or SSD that has a partitioned filesystem and press Rescan. Disks already cached or holding the system are listed above but cannot be picked."
                            } else {
                                "All of the cache drive is already assigned to existing cache slices. To cache another disk, free cache space first (deactivate a volume and repartition the cache drive), then attach the new disk and press Rescan."
                            }),
                    )
                    .into_any_element(),
            );
        }

        let busy_caption = if ui.busy {
            "Unmounting, partitioning the cache drive and building the cache\u{2026}".to_string()
        } else {
            format!(
                "A slice needs 128 MiB metadata + at least 1 GiB cache data; the rest of the largest free gap is used. Up to {} free per disk.",
                fmt_bytes(free_bytes)
            )
        };
        let add_enabled = ui.selected.is_some() && !ui.busy && !ui.loading && ui.error.is_none();
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .text_color(rgb(if ui.busy { pal().accent } else { pal().text_3 }))
                    .child(busy_caption),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(8.))
                    .child(secondary_button(
                        "add-cancel",
                        "Cancel",
                        None,
                        None,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.close_add_disk(cx);
                        }),
                    ))
                    .child(primary_button_enabled(
                        "add-confirm",
                        if ui.busy { "Adding\u{2026}" } else { "Add & cache" },
                        Some(ICON_PLUS),
                        add_enabled,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.confirm_add_disk(cx);
                        }),
                    )),
            );

        let dialog = div()
            .w(px(760.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(24.))
            .occlude()
            .child(header)
            .child(space_row)
            .child(list)
            .children(notes)
            .child(footer);

        overlay(dialog).into_any_element()
    }

    fn render_confirm_modal(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(idx) = self.deactivate_confirm else {
            return div().into_any_element();
        };
        let Some(vol) = self.status.as_ref().and_then(|s| s.volumes.get(idx)) else {
            return div().into_any_element();
        };
        let busy = self.busy.get(idx).and_then(|b| b.clone());
        let is_busy = busy.is_some();
        let raw = format!("/dev/{}", vol.origin_dev);
        let bullet = |text: String| {
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .child(div().flex_none().mt(px(8.)).size(px(5.)).rounded(px(2.)).bg(rgb(pal().text_3)))
                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(text))
        };

        let body = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(bullet("Dirty blocks are flushed to the HDD first (can take a moment).".to_string()))
            .child(bullet(format!(
                "{} is unmounted, the dm device is removed, and the mount is recreated directly from {} via its PARTUUID.",
                vol.mount, raw
            )))
            .child(bullet(format!("dm-cache-{}.service is disabled, so future boots start without the cache.", vol.id)))
            .child(bullet("The cache slice and its metadata are kept untouched, so Activate cache restores the warm cache in under a second.".to_string()))
            .child(bullet("Close anything using the mount first: if it is busy, nothing is changed and you can retry.".to_string()));

        let buttons = if is_busy {
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(icon(ICON_POWER, 16., pal().accent))
                .child(div().text_size(px(13.)).text_color(rgb(pal().accent)).child(busy.clone().unwrap_or_default()))
        } else {
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(secondary_button(
                    "deact-cancel",
                    "Cancel",
                    None,
                    None,
                    cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.deactivate_confirm = None;
                        cx.notify();
                    }),
                ))
                .child(primary_button(
                    "deact-confirm",
                    "Deactivate cache",
                    Some(ICON_POWER),
                    cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.request_deactivate(idx, cx);
                    }),
                ))
        };

        let dialog = div()
            .w(px(640.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(24.))
            .occlude()
            .child(
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(36.))
                                    .rounded(px(10.))
                                    .bg(rgb(pal().accent_tint))
                                    .border_1()
                                    .border_color(rgb(pal().accent_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(ICON_POWER, 18., pal().accent)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(pal().text))
                                            .child(format!("Deactivate cache for {}?", vol.id)),
                                    )
                                    .child(
                                        div()
                                            .font_family(MONO)
                                            .text_size(px(13.))
                                            .text_color(rgb(pal().text_3))
                                            .child(format!("{} \u{00b7} {}", vol.mount, raw)),
                                    ),
                            ),
                    )
                    .child(close_x_button(
                        "deact-x",
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            if this.busy.iter().all(|b| b.is_none()) {
                                this.deactivate_confirm = None;
                                cx.notify();
                            }
                        }),
                    )),
            )
            .child(body)
            .child(buttons);

        overlay(dialog).into_any_element()
    }

    fn render_guide_page(&self) -> gpui::AnyElement {
        let content: gpui::AnyElement = match self.page {
            Page::Guide(GuideTab::Control) => guide_control(),
            Page::Guide(GuideTab::Recovery) => guide_recovery(),
            _ => guide_setup(),
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .p(px(24.))
            .child(content)
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(pal().text_3))
                    .child("The same notes live in NOTES.md and README.md in the project folder."),
            )
            .into_any_element()
    }

    fn render_setup_wizard(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(w) = self.wizard.as_ref() else {
            return div().into_any_element();
        };
        let step_index: usize = match w.step {
            SetupStep::Welcome => 0,
            SetupStep::CacheDisk => 1,
            SetupStep::Targets => 2,
            SetupStep::Finish => 3,
        };
        let finished = w.step == SetupStep::Finish && w.result.is_some();
        let (heading, description): (&'static str, &'static str) = match w.step {
            SetupStep::Welcome => (
                "Welcome",
                "TCache turns an unused SSD or NVMe drive into a write-back cache for slower hard disks, so hot data loads at SSD speed while your files stay on the HDDs. Nothing is converted or reformatted.",
            ),
            SetupStep::CacheDisk => (
                "Select the cache drive",
                "The chosen drive is erased, split into metadata and cache space, and holds only cached blocks.",
            ),
            SetupStep::Targets => (
                "Select the disks to accelerate",
                "Pick the hard disks to speed up. Their filesystems and files are kept as they are.",
            ),
            SetupStep::Finish => {
                if finished {
                    ("Setup complete", "The new cache volumes are active and listed on the dashboard.")
                } else {
                    ("Review and finish", "Check what will change. You can go back and adjust either side.")
                }
            }
        };

        // ---- brand row + step counter + thin segmented progress
        let step_text: String = if finished {
            "Done".to_string()
        } else {
            format!("Step {} of 4", step_index + 1)
        };
        let brand_row = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon(ICON_LIST_CHECKS, 16., pal().text_2))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child("TCache")),
            )
            .child(div().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_3)).child(step_text));
        let mut progress = div().flex().gap(px(4.));
        for i in 0..4usize {
            let filled = i <= step_index;
            progress = progress.child(
                div()
                    .flex_1()
                    .h(px(3.))
                    .rounded(px(2.))
                    .bg(rgb(if filled { pal().accent } else { pal().track })),
            );
        }

        // ---- heading + one description line
        let heading_block = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .pt(px(8.))
            .child(div().text_size(px(22.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(heading))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .text_color(rgb(pal().text_2))
                    .child(description),
            );

        // ---- step content
        let content: gpui::AnyElement = match w.step {
            SetupStep::Welcome => div().into_any_element(),
            SetupStep::CacheDisk => {
                if let Some(err) = &w.load_error {
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(rgb(pal().red_text))
                        .child(format!("Could not scan drives: {err}"))
                        .into_any_element()
                } else if let Some(c) = &w.candidates {
                    let mut col = div().flex().flex_col().gap(px(12.));
                    if c.cache_disks.is_empty() {
                        col = col.child(wiz_note("No SSDs or NVMe drives were found besides the system disk."));
                    } else {
                        let mut grid = div().grid().grid_cols(2).gap(px(12.));
                        for (i, d) in c.cache_disks.iter().enumerate() {
                            let selectable = d.state == "ready" && !w.busy && !w.loading;
                            let selected = w.cache_dev.as_deref() == Some(d.dev.as_str());
                            let mut card = div()
                                .id(("wiz-cache", i))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .rounded(px(12.))
                                .bg(rgb(if selected { pal().accent_tint } else { pal().inset }))
                                .border_1()
                                .border_color(rgb(if selected { pal().accent } else { pal().border }))
                                .p(px(16.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex_none()
                                                .size(px(28.))
                                                .rounded(px(8.))
                                                .bg(rgb(if selected { pal().accent } else { pal().surface_2 }))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icon(ICON_ZAP, 16., if selected { pal().accent_fg } else { pal().text_2 })),
                                        )
                                        .child(wiz_tick(selected, selectable)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .font_family(MONO)
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(if selectable || selected { pal().text } else { pal().text_2 }))
                                                .child(d.path.clone()),
                                        )
                                        .child(div().flex_1().min_w(px(0.)))
                                        .child(
                                            div()
                                                .font_family(MONO)
                                                .text_size(px(13.))
                                                .text_color(rgb(pal().text_2))
                                                .child(fmt_bytes(d.size_bytes)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(rgb(pal().text_2))
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(d.model.trim().to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .text_color(rgb(if d.state == "has_data" { pal().accent } else { pal().text_3 }))
                                        .child(d.detail.clone()),
                                );
                            if selectable {
                                let dev = d.dev.clone();
                                card = card.cursor_pointer().hover(|s| s.bg(rgb(pal().surface_2)).border_color(rgb(pal().hover_border))).on_click(cx.listener(
                                    move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                        this.wizard_select_cache(dev.clone(), cx);
                                    },
                                ));
                            } else {
                                card = card.opacity(0.62);
                            }
                            grid = grid.child(with_focus(card, format!("wiz-cache-{i}"), selectable));
                        }
                        col = col.child(grid);
                    }
                    if !c.cache_disks.iter().any(|d| d.state == "ready") {
                        col = col.child(
                            div()
                                .text_size(px(13.))
                                .line_height(px(20.))
                                .text_color(rgb(pal().text_3))
                                .child("No unused SSD or NVMe right now. Connect an empty drive and rescan."),
                        );
                    }
                    col.into_any_element()
                } else {
                    div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Scanning drives\u{2026}").into_any_element()
                }
            }
            SetupStep::Targets => {
                let n_sel = w.targets.len();
                let sel_cache = w.cache_dev.as_ref().and_then(|cd| {
                    w.candidates.as_ref().and_then(|c| c.cache_disks.iter().find(|d| &d.dev == cd))
                });
                let cache_path = sel_cache.map(|d| d.path.clone()).unwrap_or_default();
                let pool_mib = match (&w.candidates, &w.cache_dev) {
                    (Some(c), Some(cd)) => wizard_pool_mib(c, cd, n_sel.max(1)),
                    _ => 0,
                };
                let single_gib = wizard_even_mib(pool_mib, 1) as f64 / 1024.0;

                if let Some(err) = &w.load_error {
                    div().text_size(px(13.)).text_color(rgb(pal().red_text)).child(format!("Could not scan disks: {err}")).into_any_element()
                } else if let Some(c) = &w.candidates {
                    let mut col = div().flex().flex_col().gap(px(12.));
                    if c.targets.is_empty() {
                        col = col.child(wiz_note("No uncached data partitions are available right now. Connect a disk with a filesystem and rescan."));
                    } else {
                        let mut grid = div().grid().grid_cols(2).gap(px(12.));
                        for (i, item) in c.targets.iter().enumerate() {
                            let selectable = !w.busy && !w.loading;
                            let selected = w.targets.iter().any(|t| t == &item.dev);
                            let mut card = div()
                                .id(("wiz-target", i))
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .rounded(px(12.))
                                .bg(rgb(if selected { pal().accent_tint } else { pal().inset }))
                                .border_1()
                                .border_color(rgb(if selected { pal().accent } else { pal().border }))
                                .p(px(16.))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex_none()
                                                .size(px(28.))
                                                .rounded(px(8.))
                                                .bg(rgb(if selected { pal().accent } else { pal().surface_2 }))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icon(ICON_HDD, 16., if selected { pal().accent_fg } else { pal().text_2 })),
                                        )
                                        .child(wiz_tick(selected, selectable)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .font_family(MONO)
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(pal().text))
                                                .child(item.path.clone()),
                                        )
                                        .when(!item.fs.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .font_family(MONO)
                                                    .text_size(px(12.))
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded(px(4.))
                                                    .bg(rgb(pal().surface_2))
                                                    .border_1()
                                                    .border_color(rgb(pal().border))
                                                    .text_color(rgb(pal().text_2))
                                                    .child(item.fs.clone()),
                                            )
                                        })
                                        .child(div().flex_1().min_w(px(0.)))
                                        .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_2)).child(fmt_bytes(item.size_bytes))),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(rgb(pal().text_2))
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .child(item.model.trim().to_string()),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(18.))
                                        .text_color(rgb(if item.state == "needs_unmount" { pal().accent } else { pal().text_3 }))
                                        .child(item.detail.clone()),
                                );
                            if selectable {
                                let dev = item.dev.clone();
                                card = card.cursor_pointer().hover(|s| s.bg(rgb(pal().surface_2)).border_color(rgb(pal().hover_border))).on_click(cx.listener(
                                    move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                        this.wizard_toggle_target(dev.clone(), cx);
                                    },
                                ));
                            }
                            grid = grid.child(with_focus(card, format!("wiz-target-{i}"), selectable));
                        }
                        col = col.child(grid);
                        if n_sel == 0 {
                            col = col.child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(12.))
                                    .text_color(rgb(pal().text_3))
                                    .child(format!("A single disk would get about {:.1} GiB of cache space on {}.", single_gib, cache_path)),
                            );
                        } else {
                            let used: u64 = w.sizes_mib.iter().sum();
                            let sizes_complete = w.sizes_mib.len() == n_sel;
                            let sizes_ok = sizes_complete
                                && w.sizes_mib.iter().all(|&m| m >= 1024)
                                && used <= pool_mib
                                && pool_mib >= 1024 * n_sel as u64;
                            let mut alloc = div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .pt(px(4.))
                                .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Cache space per disk"))
                                        .child(quiet_button(
                                            "wiz-even",
                                            "Even split",
                                            !w.busy && !w.loading,
                                            cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                                this.wizard_recompute_even();
                                                cx.notify();
                                            }),
                                        )),
                                );
                            for (ti, dev) in w.targets.iter().enumerate() {
                                let Some(item) = c.targets.iter().find(|t| &t.dev == dev) else { continue };
                                let mib = w.sizes_mib.get(ti).copied().unwrap_or(0);
                                let can_plus = mib + 512 <= pool_mib.saturating_sub(1024 * (n_sel as u64 - 1));
                                let can_minus = mib > 1024;
                                alloc = alloc.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text)).child(item.path.clone()))
                                        .child(div().flex_1().min_w(px(0.)))
                                        .child(wiz_step_btn(
                                            ("wiz-minus", ti),
                                            "\u{2212}",
                                            can_minus && !w.busy && !w.loading,
                                            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                                this.wizard_adjust_size(ti, -512, cx);
                                            }),
                                        ))
                                        .child(
                                            div()
                                                .w(px(88.))
                                                .text_right()
                                                .font_family(MONO)
                                                .text_size(px(13.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(rgb(pal().text))
                                                .child(format!("{:.2} GiB", mib as f64 / 1024.0)),
                                        )
                                        .child(wiz_step_btn(
                                            ("wiz-plus", ti),
                                            "+",
                                            can_plus && !w.busy && !w.loading,
                                            cx.listener(move |this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                                this.wizard_adjust_size(ti, 512, cx);
                                            }),
                                        )),
                                );
                            }
                            let line = if sizes_ok {
                                format!(
                                    "Allocated {:.2} of {:.2} GiB \u{00b7} {:.2} GiB left free",
                                    used as f64 / 1024.0,
                                    pool_mib as f64 / 1024.0,
                                    (pool_mib.saturating_sub(used)) as f64 / 1024.0
                                )
                            } else if !sizes_complete || pool_mib < 1024 * n_sel as u64 {
                                format!(
                                    "Not enough cache space: {} disks need at least {} GiB of data plus metadata, {} offers {:.2} GiB.",
                                    n_sel, n_sel, cache_path, pool_mib as f64 / 1024.0
                                )
                            } else {
                                format!("Each disk needs at least 1 GiB \u{00b7} allocated {:.2} of {:.2} GiB", used as f64 / 1024.0, pool_mib as f64 / 1024.0)
                            };
                            alloc = alloc.child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(12.))
                                    .text_color(rgb(if sizes_ok { pal().text_3 } else { pal().accent }))
                                    .child(line),
                            );
                            col = col.child(alloc);
                        }
                    }
                    col.into_any_element()
                } else {
                    div().text_size(px(13.)).text_color(rgb(pal().text_3)).child("Scanning disks\u{2026}").into_any_element()
                }
            }
            SetupStep::Finish => {
                if let Some(msg) = &w.result {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_none()
                                .size(px(40.))
                                .rounded(px(10.))
                                .bg(rgb(pal().green_tint))
                                .border_1()
                                .border_color(rgb(pal().green_border))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(18.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(pal().green))
                                .child("\u{2713}"),
                        )
                        .child(div().text_size(px(14.)).line_height(px(22.)).text_color(rgb(pal().text_2)).child(msg.clone()))
                        .into_any_element()
                } else {
                    let cache_item = w.cache_dev.as_ref().and_then(|cd| {
                        w.candidates.as_ref().and_then(|c| c.cache_disks.iter().find(|d| &d.dev == cd))
                    });
                    let (cache_path, cache_model, cache_size) = match cache_item {
                        Some(d) => (d.path.clone(), d.model.trim().to_string(), fmt_bytes(d.size_bytes)),
                        None => ("?".to_string(), String::new(), String::new()),
                    };
                    let warn = format!(
                        "Erasing {} cannot be undone. Selected disks are unmounted for a moment; their files are not changed.",
                        cache_path
                    );
                    let mut col = div()
                        .flex()
                        .flex_col()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(div().font_family(MONO).text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(cache_path.clone()))
                                .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_3)).text_ellipsis().whitespace_nowrap().child(format!("cache drive \u{00b7} {} \u{00b7} erased", cache_model)))
                                .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_2)).child(cache_size)),
                        )
                        .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)));
                    if let Some(c) = &w.candidates {
                        let mut rows = div().flex().flex_col().gap(px(8.));
                        for (ti, dev) in w.targets.iter().enumerate() {
                            if let Some(item) = c.targets.iter().find(|t| &t.dev == dev) {
                                let slice_gib = w.sizes_mib.get(ti).copied().unwrap_or(0) as f64 / 1024.0;
                                rows = rows.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .child(div().font_family(MONO).text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(item.path.clone()))
                                        .when(!item.fs.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .flex_none()
                                                    .font_family(MONO)
                                                    .text_size(px(12.))
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded(px(4.))
                                                    .bg(rgb(pal().surface_2))
                                                    .border_1()
                                                    .border_color(rgb(pal().border))
                                                    .text_color(rgb(pal().text_2))
                                                    .child(item.fs.clone()),
                                            )
                                        })
                                        .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).text_color(rgb(pal().text_3)).text_ellipsis().whitespace_nowrap().child(item.model.trim().to_string()))
                                        .child(div().font_family(MONO).text_size(px(13.)).text_color(rgb(pal().text_2)).child(format!("{:.2} GiB cache", slice_gib))),
                                );
                            }
                        }
                        col = col.child(rows);
                    }
                    col = col
                        .child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)))
                        .child(div().text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().accent)).child(warn))
                        .when(w.action_error.is_some(), |d| {
                            d.child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .text_color(rgb(pal().red_text))
                                    .child(w.action_error.clone().unwrap_or_default()),
                            )
                        });
                    col.into_any_element()
                }
            }
        };

        // ---- footer: quiet text actions on the left, primary on the right
        let targets_ready = match (&w.candidates, &w.cache_dev) {
            (Some(c), Some(cd)) if !w.targets.is_empty() && w.sizes_mib.len() == w.targets.len() => {
                let pool = wizard_pool_mib(c, cd, w.targets.len());
                let sum: u64 = w.sizes_mib.iter().sum();
                w.sizes_mib.iter().all(|&m| m >= 1024) && sum <= pool
            }
            _ => false,
        };
        let (primary_label, primary_enabled): (&'static str, bool) = match w.step {
            SetupStep::Welcome => ("Get started \u{2192}", true),
            SetupStep::CacheDisk => ("Continue \u{2192}", w.cache_dev.is_some() && !w.loading),
            SetupStep::Targets => ("Continue \u{2192}", targets_ready && !w.loading),
            SetupStep::Finish => {
                if w.result.is_some() {
                    ("Done", true)
                } else if w.busy {
                    ("Setting up\u{2026}", false)
                } else {
                    ("Erase SSD & finish", w.cache_dev.is_some() && targets_ready)
                }
            }
        };
        let mut footer_left = div().flex().items_center().gap(px(16.));
        if w.result.is_none() && !w.busy {
            if w.step == SetupStep::Welcome {
                footer_left = footer_left.child(quiet_button(
                    "wizard-close",
                    "Close",
                    true,
                    cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        this.close_wizard(cx);
                    }),
                ));
            } else {
                footer_left = footer_left.child(quiet_button(
                    "wizard-back",
                    "Back",
                    true,
                    cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                        let Some(w) = this.wizard.as_ref() else { return };
                        let prev = match w.step {
                            SetupStep::Welcome => SetupStep::Welcome,
                            SetupStep::CacheDisk => SetupStep::Welcome,
                            SetupStep::Targets => SetupStep::CacheDisk,
                            SetupStep::Finish => SetupStep::Targets,
                        };
                        this.wizard_goto(prev, cx);
                    }),
                ));
                if matches!(w.step, SetupStep::CacheDisk | SetupStep::Targets) {
                    footer_left = footer_left.child(quiet_button(
                        "wizard-rescan",
                        "Rescan",
                        !w.loading,
                        cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                            this.wizard_fetch(cx);
                        }),
                    ));
                }
            }
        } else if w.busy {
            footer_left = footer_left.child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(pal().accent))
                    .child("Erasing and partitioning the cache drive\u{2026}"),
            );
        }
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .pt(px(4.))
            .child(footer_left)
            .child(primary_button_enabled(
                "wizard-primary",
                primary_label,
                None,
                primary_enabled,
                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                    let Some(w) = this.wizard.as_ref() else { return };
                    match w.step {
                        SetupStep::Welcome => this.wizard_goto(SetupStep::CacheDisk, cx),
                        SetupStep::CacheDisk => this.wizard_goto(SetupStep::Targets, cx),
                        SetupStep::Targets => this.wizard_goto(SetupStep::Finish, cx),
                        SetupStep::Finish => {
                            if w.result.is_some() {
                                this.close_wizard(cx);
                            } else {
                                this.wizard_run(cx);
                            }
                        }
                    }
                }),
            ));

        let dialog = div()
            .w(px(560.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .rounded(px(20.))
            .bg(rgb(pal().surface))
            .border_1()
            .border_color(rgb(pal().border))
            .shadow_lg()
            .p(px(28.))
            .occlude()
            .child(brand_row)
            .child(progress)
            .child(heading_block)
            .child(content)
            .child(footer);

        overlay(dialog).into_any_element()
    }

    fn render_error_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let msg = self.error.clone().unwrap_or_default();
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .child(
                div()
                    .max_w(px(640.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .rounded(px(16.))
                    .bg(rgb(pal().surface))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .p(px(24.))
                    .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child("Cannot read cache status"))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .text_color(rgb(pal().text_2))
                            .child("The app asks a small root helper for dm-cache statistics. That call failed, so there is nothing to show yet."),
                    )
                    .child(
                        div()
                            .rounded(px(10.))
                            .bg(rgb(pal().inset))
                            .border_1()
                            .border_color(rgb(pal().border_soft))
                            .p(px(12.))
                            .font_family(MONO)
                            .text_size(px(13.))
                            .text_color(rgb(pal().red_text))
                            .child(msg),
                    )
                    .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(format!("Helper expected at {}", active_helper())))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(secondary_button(
                                "error-refresh",
                                "Try again",
                                None,
                                Some(ICON_REFRESH),
                                cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                    this.refresh(cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            )
    }

    fn render_loading(&self) -> impl IntoElement {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .child(div().text_size(px(14.)).text_color(rgb(pal().text_2)).child("Reading cache status\u{2026}"))
    }

    fn render_toast(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(toast) = &self.toast else {
            return div().into_any_element();
        };
        let (bg, border, fg, mark_color, mark) = match toast.kind {
            ToastKind::Ok => (pal().green_tint, pal().green_border, pal().green_text, pal().green, "\u{2713}"),
            ToastKind::Err => (pal().red_tint, pal().red_border, pal().red_text, pal().red, "!"),
        };
        div()
            .absolute()
            .left(px(24.))
            .right(px(24.))
            .bottom(px(50.))
            .flex()
            .justify_center()
            .child(
                div()
                    .max_w(px(860.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(12.))
                    .bg(rgb(bg))
                    .border_1()
                    .border_color(rgb(border))
                    .px(px(16.))
                    .py(px(12.))
                    .shadow_lg()
                    .child(
                        div()
                            .flex_none()
                            .size(px(20.))
                            .rounded(px(6.))
                            .bg(rgb(mark_color))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(pal().on_solid))
                            .child(mark),
                    )
                    .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(18.)).text_color(rgb(fg)).child(toast.text.clone()))
                    .child(
                        div()
                            .id("toast-dismiss")
                            .flex_none()
                            .px(px(12.))
                            .py(px(4.))
                            .rounded(px(6.))
                            .bg(rgba(pal().btn_tint_bg))
                            .text_size(px(13.))
                            .text_color(rgb(fg))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgba(pal().btn_tint_hover)))
                            .on_click(cx.listener(|this: &mut CacheApp, _: &ClickEvent, _: &mut Window, cx: &mut Context<CacheApp>| {
                                this.toast = None;
                                cx.notify();
                            }))
                            .child("Dismiss"),
                    ),
            )
            .into_any_element()
    }

    fn render_footer(&self) -> impl IntoElement {
        let left = match &self.status {
            Some(s) if !s.cache_info.model.is_empty() => format!(
                "{} \u{00b7} firmware {} \u{00b7} link {} \u{00b7} {} written \u{00b7} {} power-on hours",
                s.cache_info.model,
                s.cache_info.firmware,
                s.cache_info.link_speed,
                s.cache_info.data_written_tb.map(|t| format!("{t:.1} TB")).unwrap_or_else(|| "n/a".into()),
                s.cache_info.power_on_hours.map(fmt_num).unwrap_or_else(|| "n/a".into()),
            ),
            _ => "dm-cache \u{00b7} 64 KiB blocks \u{00b7} smq policy".to_string(),
        };
        let right = match (&self.refreshed_at, &self.status) {
            (Some(t), Some(s)) => {
                let mut bytes = 0u64;
                for v in &s.volumes {
                    bytes += v.cache_data_bytes;
                }
                format!("{t} \u{00b7} {} cache", fmt_bytes(bytes))
            }
            _ => "waiting for first snapshot".to_string(),
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .h(px(36.))
            .px(px(24.))
            .flex_none()
            .border_t_1()
            .border_color(rgb(pal().border_soft))
            .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(left))
            .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(right))
    }
}

impl Render for CacheApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Remember the window size (debounced while dragging).
        let vp = window.viewport_size();
        let (vw, vh) = (vp.width.as_f32().round() as u32, vp.height.as_f32().round() as u32);
        if vw >= 1080 && vh >= 700 && (vw != self.settings.window_w || vh != self.settings.window_h) {
            if self.last_size_save.is_none_or(|t| t.elapsed().as_millis() >= 700) {
                self.settings.window_w = vw;
                self.settings.window_h = vh;
                self.last_size_save = Some(std::time::Instant::now());
                let _ = save_settings(&self.settings);
            }
        }
        // Sidebar plus the main scroll padding (24 px each side).
        let content_w = (vp.width.as_f32() - sidebar_width(self.sidebar_collapsed) - 48.0).max(0.0);
        let modal_open = self.wizard.is_some()
            || self.add_disk.is_some()
            || self.bench.is_some()
            || self.confirm_writeback.is_some()
            || self.deactivate_confirm.is_some()
            || self.remove_confirm.is_some()
            || self.stop_confirm.is_some();
        FOCUS_ALLOWED.with(|c| c.set(!modal_open));
        let body: gpui::AnyElement = match self.page {
            Page::Disks => self.render_disks_page(cx),
            Page::Activity => self.render_activity_page(),
            Page::Guide(_) => self.render_guide_page(),
            Page::Health => self.render_health_page(cx),
            Page::Settings => self.render_settings_page(cx),
            Page::Dashboard => {
        if let Some(status) = &self.status {
            let stale_banner = self.error.as_ref().map(|err| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(10.))
                    .bg(rgb(pal().red_tint))
                    .border_1()
                    .border_color(rgb(pal().red_border))
                    .px(px(16.))
                    .py(px(12.))
                    .child(div().text_size(px(13.)).text_color(rgb(pal().red_text)).child(format!("Helper unreachable: {err} \u{2014} showing the last snapshot.")))
            });
            let cards = self.render_cards(content_w, cx);
            let overview = self.render_overview(content_w);
            let disk_warning = self.render_disk_warning(cx);
            let volumes_len = status.volumes.len();
            div()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(overview)
                .when(disk_warning.is_some(), |d| d.child(disk_warning.unwrap()))
                .when(stale_banner.is_some(), |d| d.child(stale_banner.unwrap()))
                .child(cards)
                .when(volumes_len == 0, |d| {
                    d.child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child("No volumes configured in the helper."))
                })
                .into_any_element()
        } else if self.error.is_some() {
            self.render_error_state(cx).into_any_element()
        } else {
            self.render_loading().into_any_element()
        }
            }
        };

        let root = div()
            .id("app-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(UI)
            .text_color(rgb(pal().text))
            .bg(rgb(pal().bg))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.))
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .pr(px(10.))
                            .pb(px(10.))
                            .pt(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .rounded(px(14.))
                                    .bg(rgb(pal().surface))
                                    .border_1()
                                    .border_color(rgb(pal().border_soft))
                                    .child(self.render_header(cx))
                                    .child(
                                        div()
                                            .id("main-scroll")
                                            .flex_1()
                                            .min_h(px(0.))
                                            .overflow_y_scroll()
                                            .child(div().w_full().flex().flex_col().px(px(24.)).pt(px(16.)).pb(px(16.)).child(body)),
                                    )
                                    .child(self.render_footer()),
                            ),
                    ),
            )
            .child(self.render_toast(cx));
        FOCUS_ALLOWED.with(|c| c.set(true));
        let root = root
            .child(self.render_benchmark_modal(cx))
            .child(self.render_confirm_modal(cx))
            .child(self.render_add_disk_modal(cx))
            .child(self.render_remove_modal(cx))
            .child(self.render_stop_modal(cx))
            .child(self.render_setup_wizard(cx));
        root
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--bench") {
        let vol = args.get(2).map(String::as_str).unwrap_or("");
        let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
        std::process::exit(run_headless_bench(vol, secs));
    }
    if args.get(1).map(String::as_str) == Some("--version") {
        println!("tcache {APP_VERSION}");
        return;
    }

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let saved = load_settings();
            let bw = saved.window_w.max(1080) as f32;
            let bh = saved.window_h.max(700) as f32;
            let saved_shortcuts = saved.shortcuts.clone();
            let bounds = Bounds::centered(None, size(px(bw), px(bh)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions { title: Some("TCache".into()), ..Default::default() }),
                    app_id: Some("tcache".into()),
                    window_min_size: Some(size(px(1080.), px(700.))),
                    is_resizable: true,
                    ..Default::default()
                },
                move |_window, cx| {
                    let view = cx.new(CacheApp::new);
                    let weak = view.downgrade();
                    let weak_refresh = weak.clone();
                    let weak_toggle = weak.clone();
                    cx.on_action(move |_: &Refresh, cx: &mut App| {
                        let _ = weak_refresh.update(cx, |this, cx| {
                            this.refresh(cx);
                            cx.notify();
                        });
                    });
                    cx.on_action(move |_: &ToggleSidebar, cx: &mut App| {
                        let _ = weak_toggle.update(cx, |this, cx| {
                            this.toggle_sidebar(cx);
                        });
                    });
                    macro_rules! nav_action {
                        ($act:ty, $page:expr) => {{
                            let w = weak.clone();
                            cx.on_action(move |_: &$act, cx: &mut App| {
                                let _ = w.update(cx, |this, cx| this.go_page($page, cx));
                            });
                        }};
                    }
                    nav_action!(GoDashboard, Page::Dashboard);
                    nav_action!(GoDisks, Page::Disks);
                    nav_action!(GoActivity, Page::Activity);
                    nav_action!(GoGuideSetup, Page::Guide(GuideTab::Setup));
                    nav_action!(GoGuideControl, Page::Guide(GuideTab::Control));
                    nav_action!(GoGuideRecovery, Page::Guide(GuideTab::Recovery));
                    nav_action!(GoHealth, Page::Health);
                    nav_action!(GoSettings, Page::Settings);
                    let w_close = weak.clone();
                    cx.on_action(move |_: &CloseOverlay, cx: &mut App| {
                        let _ = w_close.update(cx, |this, cx| this.close_overlay(cx));
                    });
                    let weak_capture = weak.clone();
                    let interceptor = cx.intercept_keystrokes(move |event, _window, cx| {
                        let consumed = weak_capture
                            .update(cx, |this, cx| this.handle_capture_shortcut(&event.keystroke, cx))
                            .unwrap_or(false);
                        if consumed {
                            cx.stop_propagation();
                        }
                    });
                    let _ = view.update(cx, |this, _| {
                        this.key_interceptor = Some(interceptor);
                    });
                    apply_shortcut_bindings(cx, &saved_shortcuts);
                    cx.on_action(move |_: &FocusNext, cx: &mut App| {
                        cx.defer(|cx| {
                            if let Some(w) = cx.active_window() {
                                let _ = w.update(cx, |_, window, cx| window.focus_next(cx));
                            }
                        });
                    });
                    cx.on_action(move |_: &FocusPrev, cx: &mut App| {
                        cx.defer(|cx| {
                            if let Some(w) = cx.active_window() {
                                let _ = w.update(cx, |_, window, cx| window.focus_prev(cx));
                            }
                        });
                    });
                    view
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// `tcache --bench <volume> [seconds]`: run the same three passes as the
/// Benchmark dialog without opening a window and print the results to stdout.
fn run_headless_bench(vol: &str, secs: u64) -> i32 {
    let status = match fetch_status() {
        Ok(s) => s,
        Err(_) => {
            eprintln!("cannot read cache status (helper not available)");
            return 2;
        }
    };
    let Some(v) = status.volumes.iter().find(|v| v.id == vol) else {
        eprintln!("volume '{vol}' is not reported by the helper");
        return 2;
    };
    let mount = v.mount.clone();
    if !v.mounted_through_cache {
        eprintln!("{vol} is not mounted through its dm-cache device (currently from '{}'); benchmark needs the cache active", v.mount_source);
        return 2;
    }
    if !bench::has_free_space(&mount, bench::TEST_FILE_SIZE + 256 * 1024 * 1024) {
        eprintln!("not enough free space on {mount} for the 512 MiB test file");
        return 2;
    }
    let duration = Duration::from_secs(secs.max(1));
    let cancel = AtomicBool::new(false);
    println!("benchmarking {vol} ({mount}) — {secs} s per pass, 512 MiB test file, O_DIRECT, queue depth 1");

    let cache_text = |cache: Option<(f64, u64, u64)>| match cache {
        Some((pct, hits, misses)) => format!("{pct:.0}% hits ({hits} hits / {misses} misses)"),
        None => "no cache counters".to_string(),
    };

    let say = |msg: &str| {
        use std::io::Write;
        print!("{msg}");
        let _ = std::io::stdout().flush();
    };

    say("prepare 512 MiB test file ... ");
    if let Err(e) = bench::prepare_file(&mount, bench::TEST_FILE_SIZE, &cancel) {
        println!("failed: {e}");
        return 1;
    }
    println!("ok");

    let mut failed = false;

    // sequential read
    let before = fetch_volume_counters(vol);
    let outcome = bench::seq_read(&mount, bench::TEST_FILE_SIZE, duration, &cancel);
    let after = fetch_volume_counters(vol);
    match outcome {
        Ok(r) => println!(
            "sequential read    {:>8.1} MB/s   {} read, {:.1} s   {}",
            r.mb_per_s(),
            fmt_bytes(r.bytes),
            r.elapsed.as_secs_f64(),
            cache_text(read_cache_delta(before.as_ref(), after.as_ref()))
        ),
        Err(e) => {
            println!("sequential read failed: {e}");
            failed = true;
        }
    }

    // random 4 KiB read
    let before = fetch_volume_counters(vol);
    let outcome = bench::rand_read(&mount, bench::TEST_FILE_SIZE, duration, &cancel);
    let after = fetch_volume_counters(vol);
    if failed {
        // keep going only when the earlier pass was fine
    } else {
        match outcome {
            Ok(r) => println!(
                "random 4 KiB read  {:>8} IOPS   {:.1} MB/s, {:.2} ms avg, {:.1} s   {}",
                fmt_num(r.ops),
                r.mb_per_s(),
                r.avg_ms(),
                r.elapsed.as_secs_f64(),
                cache_text(read_cache_delta(before.as_ref(), after.as_ref()))
            ),
            Err(e) => {
                println!("random 4 KiB read failed: {e}");
                failed = true;
            }
        }
    }

    // sequential write
    if !failed {
        let before = fetch_volume_counters(vol);
        let outcome = bench::seq_write(&mount, bench::TEST_FILE_SIZE, duration, &cancel);
        let after = fetch_volume_counters(vol);
        match outcome {
            Ok(r) => println!(
                "sequential write   {:>8.1} MB/s   {} written, {:.1} s (fsync after timing)   {}",
                r.mb_per_s(),
                fmt_bytes(r.bytes),
                r.elapsed.as_secs_f64(),
                cache_text(write_cache_delta(before.as_ref(), after.as_ref()))
            ),
            Err(e) => {
                println!("sequential write failed: {e}");
                failed = true;
            }
        }
    }

    if let Err(e) = bench::remove_file_checked(&mount) {
        println!("cleanup warning: {e}");
    } else {
        println!("test file removed");
    }

    if failed { 1 } else { 0 }
}

// ---------------------------------------------------------------- reusable widgets

fn logo_tile() -> impl IntoElement {
    div()
        .flex_none()
        .size(px(38.))
        .rounded(px(10.))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .bg(rgb(pal().accent))
        .shadow_sm()
        .child(div().w(px(16.)).h(px(4.)).rounded(px(2.)).bg(rgb(pal().logo_fg)))
        .child(div().w(px(16.)).h(px(4.)).rounded(px(2.)).bg(rgba((pal().logo_fg << 8) | 0xcc)))
        .child(div().w(px(10.)).h(px(4.)).rounded(px(2.)).bg(rgba((pal().logo_fg << 8) | 0x99)))
}

fn stat_tile(label: &'static str, value: String, sub: String, value_color: u32) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(px(0.))
        .flex()
        .flex_col()
        .gap(px(4.))
        .rounded(px(16.))
        .bg(rgb(pal().surface))
        .border_1()
        .border_color(rgb(pal().border_soft))
        .px(px(20.))
        .py(px(12.))
        .child(div().text_size(px(13.)).text_color(rgb(pal().text_2)).child(label))
        .child(div().font_family(MONO).text_size(px(18.)).font_weight(FontWeight::MEDIUM).text_color(rgb(value_color)).whitespace_nowrap().child(value))
        .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(sub))
}

fn metric_cell(label: &'static str, value: String, color: u32) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w(px(0.))
        .child(div().text_size(px(13.)).text_color(rgb(pal().text_3)).child(label))
        .child(div().font_family(MONO).text_size(px(14.)).font_weight(FontWeight::MEDIUM).text_color(rgb(color)).child(value))
}

fn sparkline(samples: &VecDeque<f32>, accent: u32, window_secs: u64) -> impl IntoElement {
    const H: f32 = 64.0;
    const BAR_W: f32 = 4.0;
    const GAP: f32 = 2.0;
    let width = HISTORY_LEN as f32 * BAR_W + (HISTORY_LEN as f32 - 1.0) * GAP;
    let missing = HISTORY_LEN.saturating_sub(samples.len());
    let mut bars = Vec::with_capacity(HISTORY_LEN);
    for _ in 0..missing {
        bars.push(div().w(px(BAR_W)).h(px(2.)).rounded(px(1.)).bg(rgb(pal().track)));
    }
    for &v in samples.iter() {
        let pct = (v / 100.0).clamp(0.0, 1.0);
        let h = 2.0 + pct * (H - 2.0);
        bars.push(div().w(px(BAR_W)).h(px(h)).rounded(px(1.)).bg(rgb(accent)));
    }
    let tick = |t: String| div().font_family(MONO).text_size(px(12.)).text_color(rgb(pal().text_3)).child(t);
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .w(px(width))
        .child(div().flex().items_end().gap(px(GAP)).h(px(H)).children(bars))
        .child(div().h(px(1.)).w_full().bg(rgb(pal().border)))
        .child(
            div()
                .flex()
                .justify_between()
                .child(tick(format!("-{} s", window_secs)))
                .child(tick(format!("-{} s", window_secs / 2)))
                .child(tick("now".to_string())),
        )
}

fn mode_tab(
    id: (&'static str, usize),
    label: &'static str,
    active: bool,
    disabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let base = div()
        .id(id)
        .px(px(12.))
        .py(px(8.))
        .rounded(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(label);
    let base = if active {
        base.bg(rgb(pal().accent_tint))
            .text_color(rgb(pal().accent_text))
            .border_1()
            .border_color(rgb(pal().accent_border))
    } else {
        base.text_color(rgb(pal().text_2)).border_1().border_color(rgba(0x00000000))
    };
    let key = format!("{}-{}", id.0, id.1);
    let el = base
        .when(!active && !disabled, |d| d.cursor_pointer().hover(|s| s.bg(rgb(pal().surface_2)).text_color(rgb(pal().text))))
        .when(disabled, |d| d.opacity(0.5))
        .when(!active && !disabled, |d| d.on_click(on_click));
    with_focus(el, key, !disabled)
}

fn secondary_button(
    id: &'static str,
    label: &'static str,
    hint: Option<&'static str>,
    icon_data: Option<&'static [u8]>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(12.))
        .rounded(px(10.))
        .bg(rgb(pal().surface_2))
        .border_1()
        .border_color(rgb(pal().border))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().text))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal().hover_bg)).border_color(rgb(pal().hover_border)))
        .active(|s| s.bg(rgb(pal().press_bg)))
        .on_click(on_click)
        .child(button_content(label, icon_data, 16., pal().text))
        .when(hint.is_some(), |d| {
            d.child(
                div()
                    .font_family(MONO)
                    .text_size(px(12.))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .bg(rgb(pal().inset))
                    .text_color(rgb(pal().text_3))
                    .child(hint.unwrap()),
            )
        });
    with_focus(el, id.to_string(), true)
}

fn primary_button(
    id: &'static str,
    label: &'static str,
    icon_data: Option<&'static [u8]>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(36.))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgb(pal().accent))
        .border_1()
        .border_color(rgba(pal().solid_edge))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().accent_fg))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal().accent_soft)))
        .active(|s| s.bg(rgb(pal().accent_deep)))
        .on_click(on_click)
        .child(button_content(label, icon_data, 16., pal().accent_fg));
    with_focus(el, id.to_string(), true)
}

fn danger_button(id: &'static str, label: &'static str, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(36.))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgb(pal().red))
        .border_1()
        .border_color(rgba(pal().solid_edge))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(0xffffff))
        .child(label)
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(rgb_mix(pal().red, 0xffffff, 0.15))))
                .active(|s| s.bg(rgb(rgb_mix(pal().red, 0x000000, 0.12))))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.42));
    with_focus(el, id.to_string(), enabled)
}

fn secondary_button_small(
    id: (&'static str, usize),
    label: &'static str,
    icon_data: Option<&'static [u8]>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(12.))
        .rounded(px(10.))
        .bg(rgb(pal().surface_2))
        .border_1()
        .border_color(rgb(pal().border))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().text))
        .child(button_content(label, icon_data, 16., pal().text))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(pal().hover_bg)).border_color(rgb(pal().hover_border)))
                .active(|s| s.bg(rgb(pal().press_bg)))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.42));
    with_focus(el, format!("{}-{}", id.0, id.1), enabled)
}

fn primary_button_enabled(
    id: &'static str,
    label: &'static str,
    icon_data: Option<&'static [u8]>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(36.))
        .px(px(16.))
        .rounded(px(10.))
        .bg(rgb(pal().accent))
        .border_1()
        .border_color(rgba(pal().solid_edge))
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().accent_fg))
        .child(button_content(label, icon_data, 16., pal().accent_fg))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(pal().accent_soft)))
                .active(|s| s.bg(rgb(pal().accent_deep)))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.42));
    with_focus(el, id.to_string(), enabled)
}

fn primary_button_small(
    id: (&'static str, usize),
    label: &'static str,
    icon_data: Option<&'static [u8]>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(12.))
        .rounded(px(10.))
        .bg(rgb(pal().accent))
        .border_1()
        .border_color(rgba(pal().solid_edge))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().accent_fg))
        .child(button_content(label, icon_data, 16., pal().accent_fg))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(pal().accent_soft)))
                .active(|s| s.bg(rgb(pal().accent_deep)))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.42));
    with_focus(el, format!("{}-{}", id.0, id.1), enabled)
}

fn overlay(child: impl IntoElement) -> impl IntoElement {
    div()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w_full()
        .h_full()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(pal().overlay))
        .child(child)
}

fn close_x_button(id: &'static str, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex_none()
        .size(px(30.))
        .rounded(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(pal().surface_2))
        .border_1()
        .border_color(rgb(pal().border))
        .text_size(px(16.))
        .text_color(rgb(pal().text_2))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal().hover_bg)).text_color(rgb(pal().text)))
        .on_click(on_click)
        .child("\u{00d7}");
    with_focus(el, id.to_string(), true)
}

// ---------------------------------------------------------------- guide content

fn g_text(text: String) -> impl IntoElement {
    div().text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(text)
}

fn g_step(num: &'static str, title: &'static str, body: String) -> gpui::AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .flex_none()
                .size(px(22.))
                .rounded(px(6.))
                .bg(rgb(pal().surface_2))
                .border_1()
                .border_color(rgb(pal().border))
                .flex()
                .items_center()
                .justify_center()
                .font_family(MONO)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(pal().accent))
                .child(num),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(title))
                .child(g_text(body)),
        )
        .into_any_element()
}

fn g_bullet(text: String) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(div().flex_none().mt(px(8.)).size(px(5.)).rounded(px(2.)).bg(rgb(pal().text_3)))
        .child(div().flex_1().min_w(px(0.)).text_size(px(13.)).line_height(px(20.)).text_color(rgb(pal().text_2)).child(text))
}

fn g_heading(text: &'static str) -> impl IntoElement {
    div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(text)
}

fn guide_setup() -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(16.))
        .child(g_step(
            "1",
            "One spare SSD makes your hard disks feel faster",
            "TCache takes a spare, empty solid-state drive (SSD) and uses it as a fast helper for your slower hard disks. Your files are not stored on the SSD. Instead, the SSD keeps copies of the files and programs you use most, so they open at SSD speed while the originals stay safe on the hard disks. Nothing on the hard disks is converted, moved or reformatted.".into(),
        ))
        .child(g_step(
            "2",
            "Every disk gets its own part of the SSD",
            "When the first setup finishes, the SSD is divided into one cache area per hard disk you chose, plus a tiny bookkeeping area that remembers what has been cached. A disk added later gets its own part of the space that is still free on the SSD.".into(),
        ))
        .child(g_step(
            "3",
            "Your folders stay where they are",
            "Your disks keep their normal folders and files. After setup, those folders are simply reached through the cache, so they still appear in the same place and work exactly as before. Turning the cache off does not move or convert anything.".into(),
        ))
        .child(g_step(
            "4",
            "What happens when the computer starts",
            "At startup, a small background service joins each hard disk with its cache area on the SSD before your folders are opened. If the SSD is missing or something goes wrong, startup carries on without those folders instead of getting stuck.".into(),
        ))
        .child(g_step(
            "5",
            "The app and its helper",
            "This window runs with your normal user account. When it needs disk statistics or has to switch the cache, it asks a small helper that is allowed to do only cache-related tasks, so you are not asked for a password each time. Your preferences are kept in your home folder.".into(),
        ))
        .into_any_element()
}

fn guide_control() -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(g_step(
            "1",
            "Deactivate cache",
            "Use the Deactivate button on a disk's card. The app first writes everything still waiting on the SSD back to the hard disk, closes the folder for a moment, and then opens it directly from the hard disk again. The space set aside on the SSD is kept, so the cache can be switched back on later.".into(),
        ))
        .child(g_step(
            "2",
            "Activate cache",
            "Once a disk is deactivated, the same spot offers Activate cache. Press it to close the folder briefly, reconnect it through the SSD and open it again. Anything still cached is reused, so it starts warm.".into(),
        ))
        .child(g_step(
            "3",
            "Adding another disk",
            "The Add disk button at the top right of the Dashboard lists the drives connected to the computer. Disks that are already cached and system disks are marked and cannot be picked. A new disk needs a little bookkeeping space plus at least 1 GiB of cache space on the SSD; if there is not enough room, the app tells you and changes nothing.".into(),
        ))
        .child(g_step(
            "4",
            "Mount and unmount a folder",
            "On the Disks page every cached disk has Mount and Unmount buttons. Unmount saves pending writes to the hard disk and closes the folder so the drive can be powered off safely; the cache stays active and Mount brings the folder back. Unmounting is temporary: after a restart the folder opens again as usual.".into(),
        ))
        .child(g_step(
            "5",
            "Removing a disk from the cache",
            "A disk that is deactivated or not running shows a Remove from cache option on its card. Removing frees the SSD space reserved for that disk and turns it back into a normal hard disk; the files on it are never touched. You can add it again later with Add disk.".into(),
        ))
        .child(g_text("If a folder is in use \u{2014} for example a program is running from it, or it is open in a file manager \u{2014} switching stops with a message and nothing changes. Deactivating always saves pending writes first, so nothing is lost.".into()))
        .into_any_element()
}

fn guide_recovery() -> gpui::AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(12.))
        .child(g_heading("If a folder is missing after startup"))
        .child(g_bullet("Restart the computer once \u{2014} most startup order problems clear up by themselves.".into()))
        .child(g_bullet("Your files are on the hard disk, not on the SSD. The folder can be opened straight from the hard disk without the cache; if you are not sure how, ask a technical person to mount that disk directly.".into()))
        .child(g_bullet("When the folder is available again, Deactivate cache puts that disk back on plain hard-disk access.".into()))
        .child(g_heading("If the SSD fails or is removed"))
        .child(g_text("Your files live on the hard disks and are not lost if the SSD fails. Only changes that have not yet been written back to the hard disk could be lost, and only in write-back mode. Write-through mode avoids that at the cost of slower writes. Without the SSD the hard disks still work on their own, and the app can put them back on plain hard-disk access.".into()))
        .child(g_heading("Good to know"))
        .child(g_bullet("Write-back is faster: new data lands on the SSD first and is copied to the hard disk shortly after. Write-through writes to both at once, which is slower but safe if the SSD dies.".into()))
        .child(g_bullet("Switching the mode or flushing makes the cache start learning which files are used most all over again.".into()))
        .child(g_bullet("Flushing or deactivating waits up to five minutes for pending writes. If it cannot finish in time, it stops with a message and leaves the cache on.".into()))
        .child(g_bullet("Benchmark writes a temporary 512 MiB test file through the cache. With write-back on it mostly measures the speed of the SSD, not the bare hard disk.".into()))
        .child(g_bullet("The Health page checks the cache setup and every drive's SMART health, and can start a drive's own long self-test (it takes hours; the drive stays usable). The Activity page lists what the app did this session.".into()))
        .child(g_bullet("Keyboard: every shortcut (refresh, sidebar, page switches, closing a dialog) can be changed in Settings \u{2192} Keyboard shortcuts; Tab and Shift+Tab move the focus ring and Enter or Space activates the focused button.".into()))
        .into_any_element()
}

// ---------------------------------------------------------------- settings widgets

fn settings_section(title: &'static str, desc: &'static str, body: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).text_color(rgb(pal().text)).child(title))
                .child(div().text_size(px(13.)).line_height(px(18.)).text_color(rgb(pal().text_3)).child(desc)),
        )
        .child(body)
}

fn toggle_switch(on: bool, accent: u32) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(42.))
        .h(px(24.))
        .rounded(px(8.))
        .flex()
        .items_center()
        .px(px(4.))
        .when(on, |d| d.justify_end().bg(rgb(accent)).border_1().border_color(rgba(pal().solid_edge)))
        .when(!on, |d| d.justify_start().bg(rgb(pal().track)).border_1().border_color(rgb(pal().border)))
        .child(div().size(px(15.)).rounded(px(5.)).bg(rgb(if on { pal().knob_on } else { pal().knob_off })))
}

fn toggle_row(
    id: &'static str,
    title: &'static str,
    desc: &'static str,
    on: bool,
    accent: u32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let el = div()
        .id(id)
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .rounded(px(12.))
        .bg(rgb(pal().inset))
        .border_1()
        .border_color(rgb(pal().border_soft))
        .px(px(16.))
        .py(px(12.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(pal().surface_2)).border_color(rgb(pal().hover_border)))
        .on_click(on_click)
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(rgb(pal().text)).child(title))
                .child(div().text_size(px(13.)).line_height(px(18.)).text_color(rgb(pal().text_3)).child(desc)),
        )
        .child(toggle_switch(on, accent));
    with_focus(el, id.to_string(), true)
}

// ---------------------------------------------------------------- setup wizard widgets

fn quiet_button(id: &'static str, label: &'static str, enabled: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let el = div()
        .id(id)
        .px(px(6.))
        .py(px(6.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgba(0x00000000))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(if enabled { pal().text_2 } else { pal().text_3 }))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.text_color(rgb(pal().text))).on_click(on_click))
        .when(!enabled, |d| d.opacity(0.5))
        .child(label);
    with_focus(el, id.to_string(), enabled)
}

fn wiz_note(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(rgb(pal().text_3))
        .child(text.into())
}

/// 16px rounded-square radio / checkbox: filled when selected.
fn wiz_tick(selected: bool, selectable: bool) -> impl IntoElement {
    div()
        .flex_none()
        .size(px(16.))
        .rounded(px(5.))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(rgb(if selected { pal().accent } else if selectable { pal().text_3 } else { pal().border }))
        .when(selected, |d| {
            d.bg(rgb(pal().accent)).child(div().size(px(8.)).rounded(px(3.)).bg(rgb(pal().bg)))
        })
}

// ---------------------------------------------------------------- cache split helpers

/// Cache-data pool in MiB left for `n` disks on `cache_dev` after the 1 MiB + tail
/// GPT reserve and the 128 MiB metadata partition per disk.
fn wizard_pool_mib(c: &SetupCandidates, cache_dev: &str, n: usize) -> u64 {
    let Some(d) = c.cache_disks.iter().find(|d| d.dev == cache_dev) else { return 0 };
    let total = d.size_bytes / 512;
    let usable = total.saturating_sub(2048 + 34 + 2048);
    let n = n.max(1) as u64;
    let pool_sectors = usable.saturating_sub(n * 262_144);
    (pool_sectors * 512) / (1024 * 1024)
}

/// Equal share per disk, rounded down to 256 MiB when there is at least 1 GiB each.
fn wizard_even_mib(pool_mib: u64, n: usize) -> u64 {
    let n = n.max(1) as u64;
    let per = pool_mib / n;
    if per >= 1024 { (per / 256) * 256 } else { per }
}

fn wiz_step_btn(
    id: (&'static str, usize),
    label: &'static str,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_none()
        .size(px(24.))
        .rounded(px(6.))
        .bg(rgb(pal().surface_2))
        .border_1()
        .border_color(rgb(pal().border))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(pal().text))
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(rgb(pal().hover_bg)).border_color(rgb(pal().hover_border)))
                .on_click(on_click)
        })
        .when(!enabled, |d| d.opacity(0.35))
        .child(label)
}

const SIDEBAR_W: f32 = 228.0;
const SIDEBAR_COMPACT_W: f32 = 64.0;

fn sidebar_width(compact: bool) -> f32 {
    if compact { SIDEBAR_COMPACT_W } else { SIDEBAR_W }
}

thread_local! {
    static FOCUS_MAP: std::cell::RefCell<std::collections::HashMap<String, gpui::FocusHandle>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static FOCUS_ALLOWED: std::cell::Cell<bool> = std::cell::Cell::new(true);
}

/// Create one stable FocusHandle per focusable control id (called once in CacheApp::new).
fn init_focus_map(cx: &mut Context<CacheApp>) {
    const STATIC_IDS: &[&str] = &[
        "activity", "add-cancel", "add-confirm", "add-disk-button", "add-disk-x", "add-rescan",
        "bench-again", "bench-cancel", "bench-done-close", "bench-run", "dashboard", "deact-cancel",
        "deact-confirm", "deact-x", "disk-warning-health", "disk-warning-open", "disks", "error-refresh",
        "guide-control", "guide-first-setup", "guide-recovery", "health", "refresh-button",
        "remove-cancel", "remove-confirm", "remove-x", "settings", "settings-reset", "stop-cancel",
        "stop-confirm", "stop-x", "wiz-even", "wizard-back", "wizard-close", "wizard-primary",
        "wizard-rescan", "sidebar-toggle", "health-copy-0", "set-confirm-wb", "set-confirm-deact",
        "unmount-hint-stop", "unmount-hint-dismiss",
    ];
    const TUPLE_BASES: &[&str] = &[
        "activate-button", "bench-button", "bench-dur", "deactivate-button", "flush-button",
        "health-copy", "mode-wb", "mode-wt", "set-bench", "set-poll", "set-theme", "smart-test",
        "set-accent", "shortcut-key", "stop-blockers-button", "remove-disk-button",
        "stop-deact-button", "confirm-wb", "cancel-wb", "disk-row", "wiz-cache", "wiz-target",
        "mount-action", "details-toggle",
    ];
    FOCUS_MAP.with(|m| {
        let mut m = m.borrow_mut();
        m.clear();
        for id in STATIC_IDS {
            m.insert(id.to_string(), cx.focus_handle());
        }
        for base in TUPLE_BASES {
            for i in 0..=40usize {
                m.insert(format!("{base}-{i}"), cx.focus_handle());
            }
        }
    });
}

fn focus_for(key: &str) -> Option<gpui::FocusHandle> {
    FOCUS_MAP.with(|m| m.borrow().get(key).cloned())
}

/// Make a helper-built control a Tab stop with an accent focus ring (when enabled
/// and not blocked by an open dialog).
fn with_focus(el: gpui::Stateful<gpui::Div>, key: String, enabled: bool) -> gpui::Stateful<gpui::Div> {
    if !enabled || !FOCUS_ALLOWED.with(|c| c.get()) {
        return el;
    }
    let Some(fh) = focus_for(&key).map(|h| h.tab_stop(true)) else { return el };
    el.track_focus(&fh)
        .focus(|s| s.border_1().border_color(rgb(pal().accent)))
}

struct SidebarTip {
    text: &'static str,
}

impl Render for SidebarTip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(8.))
            .bg(rgb(pal().surface_2))
            .border_1()
            .border_color(rgb(pal().border))
            .px(px(10.))
            .py(px(6.))
            .text_size(px(12.))
            .text_color(rgb(pal().text))
            .child(self.text)
    }
}

fn sidebar_toggle(compact: bool, on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> impl IntoElement {
    let (icon_data, tip) = if compact {
        (ICON_PANEL_OPEN, "Show sidebar (Ctrl+B)")
    } else {
        (ICON_PANEL_CLOSE, "Hide sidebar (Ctrl+B)")
    };
    let base = div()
        .id("sidebar-toggle")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |_window, cx| cx.new(|_| SidebarTip { text: tip }).into())
        .on_click(on_click);
    let base = if compact {
        base.size(px(38.))
            .rounded(px(10.))
            .bg(rgb(pal().accent_tint))
            .border_1()
            .border_color(rgb(pal().accent_border))
            .hover(|s| s.bg(rgb(pal().accent_tint_hover)))
            .child(icon(icon_data, 18., pal().accent))
    } else {
        let el = base
            .size(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgba(0x00000000))
            .hover(|s| s.bg(rgb(pal().surface_2)))
            .child(icon(icon_data, 17., pal().text_3));
        return with_focus(el, "sidebar-toggle".to_string(), true);
    };
    with_focus(base, "sidebar-toggle".to_string(), true)
}

fn sidebar_group(label: &'static str, compact: bool, items: Vec<gpui::AnyElement>) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .when(compact && !label.is_empty(), |d| {
            d.child(div().h(px(1.)).w_full().bg(rgb(pal().border_soft)).mb(px(6.)))
        })
        .when(!compact, |d| {
            d.child(
                div()
                    .px(px(10.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(pal().text_3))
                    .child(label),
            )
        })
        .children(items)
}

fn sidebar_item(
    key: &'static str,
    label: &'static str,
    icon_data: &'static [u8],
    active: bool,
    compact: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let base = div()
        .id(key)
        .flex()
        .flex_none()
        .items_center()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(rgba(0x00000000))
        .cursor_pointer()
        .on_click(on_click)
        .when(compact, |d| {
            d.justify_center()
                .h(px(36.))
                .tooltip(move |_window, cx| cx.new(|_| SidebarTip { text: label }).into())
        })
        .when(!compact, |d| d.gap(px(10.)).h(px(34.)).px(px(10.)).text_size(px(14.)));
    let base = if active {
        base.bg(rgb(pal().surface_2)).text_color(rgb(pal().text)).font_weight(FontWeight::MEDIUM)
    } else {
        base.text_color(rgb(pal().text_2)).hover(|s| s.bg(rgb(pal().press_bg)).text_color(rgb(pal().text)))
    };
    let el = base
        .child(icon(icon_data, 18., if active { pal().accent } else { pal().text_3 }))
        .when(!compact, |d| d.child(label));
    with_focus(el, key.to_string(), true)
}

fn usage_bar(used: u64, total: u64, color: u32) -> impl IntoElement {
    let grow = (util_pct(used, total) / 100.0).max(0.0) as f32;
    let mut bar = div().flex().h(px(4.)).w_full().rounded(px(1.)).bg(rgb(pal().track)).overflow_hidden();
    if grow > 0.0 {
        bar = bar.child(div().h_full().flex_grow(grow).bg(rgb(color)));
    }
    if 1.0 - grow > 0.0 {
        bar = bar.child(div().h_full().flex_grow((1.0 - grow).max(0.001)));
    }
    bar
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_keys_round_trip() {
        for page in [
            Page::Dashboard,
            Page::Disks,
            Page::Guide(GuideTab::Setup),
            Page::Guide(GuideTab::Control),
            Page::Guide(GuideTab::Recovery),
            Page::Health,
            Page::Settings,
        ] {
            assert_eq!(page_from_key(page_key(page)), page);
        }
        assert_eq!(page_from_key("nonsense"), Page::Dashboard);
    }

    #[test]
    fn compact_counts_shorten_large_numbers() {
        assert_eq!(fmt_compact(999), "999");
        assert_eq!(fmt_compact(1_500), "1.5k");
        assert_eq!(fmt_compact(33_628_998), "33.6M");
    }

    #[test]
    fn desktop_preference_parsers() {
        assert_eq!(parse_gsettings_scheme("'prefer-dark'\n"), Some(true));
        assert_eq!(parse_gsettings_scheme("'prefer-light'\n"), Some(false));
        assert_eq!(parse_gsettings_scheme("'default'\n"), Some(false));
        assert_eq!(parse_gsettings_scheme(""), None);
        assert_eq!(parse_portal_scheme("(<<uint32 1>>,)\n"), Some(true));
        assert_eq!(parse_portal_scheme("(<<uint32 2>>,)\n"), Some(false));
        assert_eq!(parse_portal_scheme("(<<uint32 0>>,)\n"), None);
    }

    #[test]
    fn shortcut_display_and_defaults() {
        assert_eq!(pretty_shortcut("ctrl-b"), "Ctrl+B");
        assert_eq!(pretty_shortcut("shift-tab"), "Shift+Tab");
        assert_eq!(pretty_shortcut("escape"), "Esc");
        assert_eq!(shortcut_default("toggle_sidebar"), "ctrl-b");
        assert_eq!(SHORTCUTS.len(), 11);
    }

    #[test]
    fn container_hint_matches_docker_and_podman_only() {
        assert!(container_hint("could not unmount /mnt/x \u{2014} still in use. Still in use by Docker containers: a.").is_some());
        assert!(container_hint("Still in use by Podman container: p.").is_some());
        assert!(container_hint("could not unmount /mnt/x \u{2014} still in use. Still in use by 3 processes: node (1).").is_none());
    }

    #[test]
    fn smart_diffs_reports_only_increases() {
        assert!(smart_diffs([8, 8, 8, 0], [8, 8, 8, 0]).is_empty());
        assert!(smart_diffs([8, 8, 8, 0], [7, 8, 8, 0]).is_empty());
        let d = smart_diffs([8, 8, 8, 0], [9, 10, 8, 2]);
        assert_eq!(d.len(), 3);
        assert!(d[0].starts_with("reallocated 8 \u{2192} 9"));
        assert!(d[1].starts_with("pending 8 \u{2192} 10"));
        assert!(d[2].starts_with("media errors 0 \u{2192} 2"));
    }

    #[test]
    fn palette_has_distinct_dark_and_light_with_accents() {
        let d = Palette::dark(AccentChoice::Amber);
        let l = Palette::light(AccentChoice::Amber);
        assert!(!d.is_light && l.is_light);
        assert_ne!(d.bg, l.bg);
        assert_ne!(d.accent, l.accent);
        assert_eq!(d.accents[0], d.accent);
        assert_eq!(l.accents.len(), 5);
        for c in AccentChoice::ALL {
            if c != AccentChoice::Amber {
                assert_ne!(Palette::dark(c).accent, Palette::dark(AccentChoice::Amber).accent);
                assert_ne!(Palette::light(c).accent, Palette::light(AccentChoice::Amber).accent);
            }
        }
        assert_eq!(rgb_mix(0x000000, 0xffffff, 0.5), 0x808080);
    }

    #[test]
    fn old_settings_json_gets_new_defaults() {
        let old = r#"{"poll_secs":5,"bench_secs":3,"confirm_writeback":false,"confirm_deactivate":false}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.poll_secs, 5);
        assert!(s.theme == ThemeMode::System);
        assert!(s.accent == AccentChoice::Amber);
        assert!(!s.sidebar_compact);
        assert_eq!(s.last_page, "dashboard");
        assert_eq!((s.window_w, s.window_h), (1220, 850));
    }

    #[test]
    fn bench_numbers_and_records_round_trip() {
        assert_eq!(parse_leading_num("512.3 MB/s"), 512.3);
        assert_eq!(parse_leading_num("1,234 IOPS"), 1234.0);
        assert_eq!(parse_leading_num("soon"), 0.0);
        let rec = BenchRecord {
            volume: "data1".into(),
            at: "2026-12-27 23:50".into(),
            mode: "write-back".into(),
            duration_s: 5,
            seq_read_mbs: 512.3,
            rand_read_iops: 1234.0,
            seq_write_mbs: 480.1,
        };
        let json = serde_json::to_string(&vec![rec]).unwrap();
        let back: Vec<BenchRecord> = serde_json::from_str(&json).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].rand_read_iops, 1234.0);
        assert_eq!(back[0].at, "2026-12-27 23:50");
    }
}
