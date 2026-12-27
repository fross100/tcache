# TCache — Rust + GPUI desktop app (formerly Optane Cache)

A native dashboard for the Optane M10 dm-cache volumes on this machine (`podaci` on
`/mnt/podaci`, `frossbit` on `/mnt/frossbit`). Built with **Rust** and **GPUI 0.3**
(Zed's GPU-rendered UI framework, Wayland backend).

![dashboard](screenshots/dashboard.png)

Note: `dashboard.png`, `disks.png`, `guide_*.png`, `settings.png` show the current
page-based sidebar build; older captures (wizard_*, add_disk, bench_*, etc.) predate
it;
`settings.png`, `benchmark_setup.png`, `deactivate_confirm.png`, `bench_run*.png`,
`deactivated.png`, `guide_*.png`, `bench_*.png` and `write-*.png` were captured before the
unslop pass (same layout and features; small differences in weights, sizes, units and
accent usage).

More states: [compact icon-only sidebar](screenshots/sidebar_compact.png),
[activity page](screenshots/activity.png),
[health checks page](screenshots/health.png),
[activate blocked by containers](screenshots/activate_blocked.png),
[stop containers confirmation](screenshots/stop_confirm.png),
[SMART getting worse alert](screenshots/smart_alert.png),
[remove-disk confirmation](screenshots/remove_confirm.png),
[light theme](screenshots/theme_light.png),
[dark theme with teal accent](screenshots/theme_dark_teal.png),
[light settings with blue accent](screenshots/settings_light.png),
[write-through](screenshots/write-through.png),
[dirty data waiting for write-back](screenshots/write-back-dirty.png),
[benchmark running](screenshots/bench_running.png),
[benchmark results](screenshots/bench_done.png),
[cache deactivated](screenshots/deactivated.png),
[deactivate confirmation](screenshots/deactivate_confirm.png),
[add disk dialog](screenshots/add_disk.png),
[first setup: welcome](screenshots/wizard_welcome.png),
[first setup: cache disk](screenshots/wizard_cache_disk.png),
[first setup: disks to cache](screenshots/wizard_targets.png),
[first setup: review](screenshots/wizard_review.png),
[first setup: done](screenshots/wizard_done.png),
[settings page](screenshots/settings.png),
[benchmark dialog with the saved default pass length](screenshots/benchmark_setup.png),
[guide: first setup](screenshots/guide_setup.png),
[guide: deactivate / activate](screenshots/guide_control.png),
[guide: recovery](screenshots/guide_recovery.png).

## What it does

- Left **sidebar** (228 px, flat dark panel) with a brand row (logo tile, "Optane
  Cache", "dm-cache manager", panel toggle button), grouped navigation with small
  uppercase group labels, a 1.5-stroke icon per row and the active row highlighted
  (rounded 8 px, amber icon). The panel toggle (or **Ctrl+B**) collapses the sidebar
  to a 64 px icon-only rail: rows keep their icons with tooltips, groups are separated
  by thin lines, the toggle turns into an amber square at the top, the live status
  shrinks to its dot, and the main content gets the freed width. Tooltip on the
  expanded toggle: "Hide sidebar (Ctrl+B)" / collapsed: "Show sidebar (Ctrl+B)".
  See `screenshots/sidebar_compact.png`.
  Sidebar items switch the main view to another **page**; they never open popups:
  - **CACHE** — *Dashboard* (gauge), *Disks* (hard-drive icon: every physical drive
    and partition with its role, filesystem free space and SMART health),
    *Activity* (history icon: the session's action log).
  - **SYSTEM** — *Settings* (sliders).
  - **SUPPORT** (pinned to the bottom of the sidebar) — *First setup* (list-checks),
    *Activate & deactivate* (power), *Recovery & tips* (circle-help): three separate
    pages, one sidebar entry each.
  - Bottom: live status (coloured dot + "Live · auto refresh N s", or the helper
    error text).
  The main area keeps a 72 px header with the page title, a one-line description and
  the *Refresh* button (R). On Dashboard the amber **Add disk** button sits beside
  *Refresh*; Benchmark stays on each active volume card. Only Add disk, Benchmark and
  the inline confirmations open as dialogs over the current page. The First setup
  wizard is not a sidebar item: it pops up by itself on first run while no volumes
  are configured yet (and never again once volumes exist).
- **Themes**: Dark (original palette) and Light (light surfaces, dark text, deeper
  accent shades for contrast) plus *Follow system*; selected segments (Write-back / Write-through, theme,
  poll and benchmark tabs, guide tabs) use an accent-tinted background, accent border
  and accent text so the active choice is clear on both themes — which is re-read every 5 s while
  the app runs, so changing the desktop preference switches the app live. Choose the
  accent in Settings → Appearance.
- **Responsive layout**: the main area (window width minus the sidebar — 228 px, or
  64 px when compact — and 24 px padding each side) uses the full available width on every page — the Disks,
  Settings and guide cards are no longer capped at fixed widths. The dashboard adapts
  to the content width: the four overview tiles sit in one row at 860 px and wider,
  otherwise 2 × 2; volume cards sit side by side at 880 px and wider, otherwise one
  per row (3+ volumes use a 2-column grid when wide). Checked at 1080 × 700
  (minimum), 1220 × 850 (default), 1600 × 950 and 1900 × 1050.
- Polls both dm-cache devices every 2 s (`r` refreshes immediately, `Ctrl+B` toggles
  the compact sidebar).
- Shows per volume: read hit rate, hits/misses, promotions/demotions, dirty blocks,
  cache slice usage, origin disk model/size/usage, assembly + mount state, and a
  96-second sparkline of the interval read-hit rate.
- Overview tiles: overall read hit rate, total Optane cache in use, unwritten data,
  Optane temperature / life used / SMART health.
- **Cache mode** segmented control: switches write-back ↔ write-through live
  (`dmsetup suspend` → `reload` → `resume`) and writes the mode into the volume's
  systemd unit so the next boot comes up the same way. Turning **write-back** on asks
  for an inline confirmation because unwritten data then lives only on the Optane.
- **Flush to HDD** (enabled when there are dirty blocks): reloads the table with the
  dm-cache `cleaner` policy, waits for the dirty counter to reach zero (up to 180 s),
  then restores `smq`. Message explains that policy hints were reset. While flushing
  (or flushing as part of Deactivate) the card shows live progress from the polled
  counters: "Flushing… 96.0 MiB left · 62% written" plus a thin progress bar.
- **Drive health warning**: the dashboard polls `disks` at startup and every 30 s;
  when any drive reports SMART trouble (health failed, reallocated / pending /
  uncorrectable sectors or NVMe media errors) an amber banner (red for SMART failed)
  appears under the overview tiles — e.g. "Drive health warning: <model> — 8
  reallocated sectors · 8 pending sectors · 8 uncorrectable sectors." with an
  **Open Disks** and **Open Health** buttons, plus a second line of advice: back up
  first, pending sectors can clear after a full surface rewrite, reallocated sectors
  are permanent, run a long self-test on the Health page.
- **Health page** (sidebar → SYSTEM → *Health*, or **Ctrl+6**): the helper's `check`
  command lists the checks with OK / WARN / FAIL / RUN chips (19 rows on this
  machine), including one **SMART test** row per SATA drive with its last self-test
  (type, result, power-on hours, first error LBA if any) and a **Run long test**
  button that calls `smart-test <disk>` (`smartctl -t long`). While a test runs the
  row shows RUN with progress text; the result appears there when it finishes
  (typically 3–4 h for 2 TB; the drive stays usable). NVMe drives without an ATA
  self-test log have no test row. — helper + sudoers + automounter
  rule installed, cache drive + free space, SMART per drive, and per volume: Optane
  slices found, boot unit exists & enabled, fstab points at the right device
  (mapped vs raw), mount state (active / deactivated / not running), and a
  **boot unit devices** check: every `Requires=`/`After=` partuuid device name in the
  unit must be well-formed (`dev-disk-by\x2dpartuuid-<uuid>.device`) and exist, and
  every `/dev/disk/by-partuuid/...` path in `ExecStart` must exist (catches the broken
  dependency that kept a volume from coming up after boot). Summary line
  ("18 ok · 2 warnings · 0 failed" on this machine); re-checked every 30 s while open
  and on Refresh. **Copy diagnostics** button copies a JSON bundle (version,
  timestamp, settings, status, check, disks, benchmarks) to the clipboard.
  See `screenshots/health.png`, `stop_confirm.png`, `activate_blocked.png`.
- **Disk health got worse alert**: every background `disks` refresh compares the raw
  SMART trouble counters (reallocated, pending, uncorrectable sectors, NVMe media
  errors) with the previous sample; if any grows, an error toast names the drive and
  the change (e.g. "ST2000DM006-2DM164: pending 8 → 10"), the same line is logged on
  the Activity page, and a desktop notification is sent with `notify-send`
  (`-a TCache -u critical`).
- **Stop containers & activate**: when Activate fails because Docker containers hold
  the mount, the card shows *"Docker containers are holding this folder."* with a
  **Stop containers & activate…** link → confirmation dialog explaining what is
  stopped (containers are not restarted automatically) → helper
  `stop-blockers-activate <vol>` stops exactly those containers (`docker stop` /
  `podman stop`), refuses (naming them) if host processes still hold files in the
  folder, then runs the normal activate. The same works for **Deactivate**
  (`stop-blockers-deactivate`, link appears on the active card when deactivation is
  blocked by containers). See `screenshots/activate_blocked.png`, `stop_confirm.png`.
- **Remove a disk from the cache** (inactive/deactivated volume card → *Remove from
  cache…*): confirmation dialog explains what is deleted (Optane metadata + cache
  data partitions, boot unit, registry entry) and what stays (the filesystem and all
  files on the hard disk, which keeps mounting as a plain disk). Runs helper
  `remove-disk <id>`; refuses while the volume is still cached ("Deactivate first").
  Helper puts the fstab entry back on raw PARTUUID, disables/removes the unit, calls
  `sfdisk --force --delete` for the two Optane partitions and drops the volume from
  volumes.json. Success path not exercised on real hardware; refusal paths tested.
- **Activity page** (sidebar → CACHE → *Activity*, or **Ctrl+3**; `screenshots/activity.png`):
  in-memory log of the last 30 actions (this session), newest first — time, green/red
  dot and the helper's message (mode switches, flush, deactivate/activate, add/remove
  disk, first setup). Summary line shows the count; note says it lives for the app
  session only. The dashboard no longer shows the activity card.
- **Disks** (sidebar → *Disks* page; helper `disks`, read-only): one card per physical
  drive (Optane cache, data disks, system disk) with model, path, size, kind (NVMe /
  SSD / HDD), serial, role chip, SMART health line (temperature, power-on hours,
  life used, reallocated / pending sectors when present). Under each drive every
  partition shows its path, filesystem badge, label, role text (cached as which
  volume, cache metadata/data slice, system, not mounted) and, when a filesystem size
  is known, free space with a thin usage bar. Mounted filesystems are measured with
  statvfs, unmounted ext2/3/4 partitions with `tune2fs -l`; the Optane card and the
  page summary show how much space on the Optane is still free for new cache slices.
- **Remembered UI state**: compact sidebar (true/false), last page and window size
  are saved in `settings.json` (`sidebar_compact`, `last_page`, `window_w`,
  `window_h`) and restored on the next start; the window opens at the saved size
  (clamped to the 1080 × 700 minimum, size writes debounced while dragging).
- **Keyboard shortcuts**: `R` refresh · `Ctrl+B` sidebar compact/expanded ·
  `Ctrl+1…8` Dashboard, Disks, Activity, First setup, Activate & deactivate,
  Recovery & tips, Health, Settings · `Esc` closes the open dialog · `Tab` /
  `Shift+Tab` move focus through the sidebar rows, header buttons, mode tabs and all
  helper-built buttons (pages + dialogs) with an accent focus ring; `Enter` / `Space`
  activates the focused control. Inline custom rows (wizard option cards, add-disk
  disk rows, settings switches/accent swatches, the small inline row links) are still
  mouse-only. **Every shortcut except Tab/Shift+Tab can be changed** in Settings →
  Keyboard shortcuts: click its key chip, press the new key combination; it is saved
  in `settings.json` (`shortcuts` map), a conflicting combination swaps the two
  actions, clicking the chip again cancels, and *Reset defaults* restores everything.
  See `screenshots/shortcuts_capture.png`.
- **Benchmark history**: completed runs are appended to
  `~/.config/optane-cache/benchmarks.json` (volume, date/time, mode, pass length,
  seq read MB/s, 4K read IOPS, seq write MB/s; newest 20 per volume). The Benchmark
  dialog lists the newest 5 saved runs with a "vs older run" delta for each value,
  so cache-on/cache-off or before/after changes can be compared.
- **Settings** (sidebar → *Settings*): page with
  - **Appearance** — **Theme**: *Follow system* / *Light* / *Dark*; *Follow system*
    reads the desktop colour preference (`gsettings get org.gnome.desktop.interface
    color-scheme`, falling back to the XDG portal `org.freedesktop.appearance
    color-scheme`; dark if neither answers), re-checked when the app starts and each
    time the Settings page opens. **Accent colour**: five swatches — Amber, Teal,
    Blue, Violet, Green — used for the primary buttons, active sidebar icon, toggles,
    wizard/progress highlights, disk chips and the first volume card's chart. Both
    are applied immediately, saved in `settings.json` (`"theme": "system" | "light" |
    "dark"`, `"accent": "amber" | ...`) and reset by *Reset defaults*. Every colour in
    the app comes from one palette (dark and light variants; accent tints/borders are
    mixed from the chosen accent), so tooltips, modals, toasts, the compact sidebar and
    the Disks/Guide pages all follow the theme. See `theme_light.png`,
    `theme_dark_teal.png`, `settings_light.png`.
  - **Refresh** — auto-refresh interval 1 / 2 / 5 / 10 s. It drives the polling loop
    directly (the helper loop sleeps for the stored interval); sidebar live status
    ("Live · auto refresh N s"), footer ("refreshed every N s") and sparkline caption ("last 48·N s")
    follow it.
  - **Benchmark default** — pass length 3 / 5 / 10 s pre-selected when the Benchmark
    dialog opens (still changeable per run inside the dialog).
  - **Confirmation prompts** — flat rounded-square switches for "Ask before turning
    write-back on" and "Ask before deactivating a cache". Switching one off makes that
    action run immediately (with its existing busy state / toast).
  - **Stored settings** — shows the file path, one-click **Reset defaults**.
  Saved automatically as JSON to `~/.config/optane-cache/settings.json`
  (`$XDG_CONFIG_HOME` respected); invalid values fall back to defaults (2 s, 5 s,
  both prompts on). Only the GUI reads it; units, fstab and helper are untouched.
- **First setup wizard** (popup dialog; opens by itself on first run when no volumes
  are configured yet; no sidebar item). Minimal card: brand row
  ("TCache" + "Step N of 4"), thin four-segment progress bar, one heading, one
  description line, and quiet text actions on the left with a single amber primary on
  the right.
  1. **Welcome** — only the heading "Welcome" and one paragraph on what the app does.
  2. **Select the cache drive** — 2-column grid of option cards (small icon tile,
     rounded-square tick, device path + size, model, status line) for whole SSD/NVMe
     drives from `setup-candidates`; only an empty, unmounted, non-system drive with
     no filesystems is selectable; one line below says what happens to it (erased,
     split into metadata + cache space, holds only cached blocks). Quiet *Back* and
     *Rescan* on the left, *Continue →* on the right.
  3. **Select the disks to accelerate** — 2-column selectable cards for uncached data
     partitions (HDD icon, path + fs badge + size, model, state/detail). Below the grid,
     **Cache space per disk**: one row per selected disk with `−` / size in GiB / `+`
     (0.5 GiB steps, minimum 1 GiB, never past what is left of the pool) and a quiet
     *Even split* reset. Raising one disk takes the space from the other disks (largest
     first); lowering one leaves the freed space free for *Add Disk* later. One mono line
     shows allocated and left-free GiB (`+`/`−` disabled when a move is impossible).
     Quiet *Back* / *Rescan*, *Continue →*.
  4. **Review and finish** — compact summary: cache drive line marked "erased", target
     rows with the chosen cache size, amber warning line → **Erase SSD & finish** runs
     `setup <cache_dev> <targets> <sizes_mib>` → success card ("Setup complete", check
     tile, created volumes) with **Done**.
  How the cache capacity is divided: the helper takes the SSD's usable sectors (total
  minus the 1 MiB GPT head and the 33-sector tail), subtracts **128 MiB metadata per
  target**, and shares the remaining cache-data pool: `pool_sectors = usable − n ×
  262144`; an explicit MiB share per target is used when the wizard sends one, otherwise
  the pool is split evenly (the wizard's *Even split* rounds down to 256 MiB and lets
  you adjust per disk in 512 MiB steps). Each share must be ≥ 1 GiB (2 097 152 sectors)
  and their sum ≤ the pool; unused space stays free for **+ Add Disk**. Metadata is
  always taken off the top before any data is shared out. Worked example: a 13.41 GiB
  Optane M10 with 2 targets → 2 × 128 MiB metadata + ~6.58 GiB cache data each.
  Helper `setup` wipes only the cache drive, unmounts targets, zeroes metadata, writes
  unit + fstab + registry entries, enables/starts/mounts each volume, and rolls
  everything back on any failure. The success path has not yet been run on real spare
  hardware here (no spare empty SSD and no uncached HDD partition on this machine).
- **Add Disk** (amber *Add disk* button in the Dashboard header beside *Refresh*; opens a dialog): it asks the
  helper for `candidates` and lists every recognised block partition with model, size,
  filesystem, label and a state chip — *Available*, *Will unmount*, *Cached* (already a
  cache volume), *System disk* (holds `/`, `/boot`, `/home`, …) or *Not eligible*
  (no filesystem, whole disk without partitions, swap/LUKS/LVM). Available rows are
  selectable; **Add & cache** calls `add-disk <dev>`, which unmounts the partition if
  needed, appends a 128 MiB metadata + data partition from the largest free gap on the
  Optane (data = rest of that gap, minimum 1 GiB), zeroes the metadata, writes a
  dm-cache unit + fstab entry, registers the volume in
  `/var/lib/optane-cache/volumes.json` and mounts it through the cache; any failure
  rolls everything back. The dialog shows Optane free space up front and, when no
  partition can be added, says why. Volumes are now data-driven: new ones show up as
  extra cards (accent colours cycle amber, teal, indigo, orchid, green), and the
  benchmark/headless mode picks them up automatically.
- **Unslop polish pass** (audit + direction in `NOTES.md`): 4px spacing grid; ink
  neutral ramp (`#0b0d14` / `#11141c` / `#1a1e28`, text `#eef0f5` / `#a3a9b8` /
  `#7a8296`); type collapsed to 7 sizes (12/13/14/16/18/22/32) and weights 500/600;
  icons at stroke 1.5, 16px in buttons / 18px in tiles; no card colour strips or
  tinted active tabs (active = raised surface + hairline); amber only on the primary
  action, logo and dirty-data warning, per-volume hue only in data (status lamp,
  sparkline, slice bar); stat tiles are numbers only; units unified to GiB/MiB/KiB
  and 1-decimal percentages; radii 4/6/10/12/16/20; the read-hit-rate history is drawn
  as a small chart with baseline and `-96 s / -48 s / now` mono ticks.
- **Flat theme with squircle-style rounding**: no gradients anywhere. The window
  background is one flat `#0d1117`; accent colours are solid amber / teal (primary
  buttons are flat amber with darker hover/press tones, the logo tile is flat amber).
  All shapes are rounded rectangles — cards 20 px, modals 22 px, stat tiles 16 px,
  inner panels 12–14 px, buttons 10 px (small 9 px), chips 6–7 px; status dots, step
  markers, checkboxes and toasts are small rounded squares, and progress bars have
  2–3 px corners. No full circles or pill shapes remain.
- **Text overflow fix**: flex text children that wrap now carry `min_w(px(0.))`, so
  long bullet lines (e.g. the Deactivate dialog) wrap inside the dialog instead of
  running past its border.
- **Icons** beside the actions (inline Lucide-style SVGs embedded in the binary and
  tinted with the button text colour): gauge on **Benchmark**, download arrow on
  **Flush to HDD**, power on **Deactivate**, lightning on **Activate cache / Activate
  now**, play on **Run benchmark / Run again**, rotate on **Refresh**; sidebar rows
  use gauge (Dashboard), hard drive (Disks), sliders (Settings), list-checks (First
  setup), power (Activate & deactivate) and circle-help (Recovery & tips).
- **Deactivate cache** (bottom-right of an active volume card): confirms with a modal
  that lists what will happen, then asks the helper to flush dirty blocks, unmount the
  cached volume, remove the dm device, rewrite the fstab line to the raw HDD (by
  PARTUUID), disable `dm-cache-<vol>.service` and mount the HDD directly. The Optane
  partitions and metadata are kept, so the card switches to "Cache deactivated" with
  an **Activate cache** button that rebuilds the dm device from the existing metadata
  and remounts through it (warm cache, ~1 s). The helper refuses and changes nothing
  if the mount is in use, and names what holds it: Docker containers whose bind mounts
  come from under the folder, then processes whose working directory or open files
  are inside it (up to four names + total, e.g. "Docker containers: immich_server,
  immich_postgres, ...; 27 processes: npm exec (874656), node (874657), +23 more").
  The same "Still in use by ..." detail is appended to the unmount failures of
  Activate, Add disk and First setup.
- **Guide pages** (sidebar → SUPPORT: *First setup*, *Activate & deactivate*,
  *Recovery & tips* — three separate pages, no shared tabs): plain-language text for
  non-technical users that never mentions this machine's hardware model, disk names,
  volume names or command lines. *First setup* (what the SSD cache does, one cache
  area per disk, folders stay in place, startup order, the app and its helper),
  *Activate & deactivate* (what the two buttons do, adding another disk, removing a
  disk, files in use), *Recovery & tips* (missing folder after startup, SSD failure,
  write-back vs write-through, flushing, benchmark, the Health/SMART self-test page
  and Activity page, keyboard shortcuts). Technical details stay in NOTES.md / README.md.
- **Benchmark** (sidebar → *Benchmark* for the first cached volume, or the button on
  each active volume card) opens a modal that runs three
  single-threaded O_DIRECT passes (queue depth 1) on a temporary 512 MiB file at the
  volume root: **sequential read** (1 MiB blocks, MB/s), **random 4 KiB read**
  (IOPS, MB/s, average latency) and **sequential write** (1 MiB blocks, MB/s, fsync
  after timing). Pass length is 3 / 5 / 10 s. A live step list and progress bar show
  the current pass; results come with a "Cache during the pass" column (dm-cache
  read/write hits and misses measured via the helper before and after each pass);
  earlier runs of the session are listed underneath. The test file is removed when
  the run ends or is cancelled. Nothing else on the volume is touched.
  - Same benchmark headless: `optane-cache-gui --bench <podaci|frossbit> [seconds]`.
- Handles the "not assembled" case (e.g. `podaci` before its first reboot) with an
  explanation instead of zeros; shows an error card with a retry button when the helper
  cannot be reached; toast messages confirm or explain every action.
- Single instance of the visual language: dark slate surfaces, amber for `podaci`,
  teal for `frossbit`, mono (`JetBrainsMono Nerd Font`) for numbers, Noto Sans for UI.
  Window floats at 1220×850, centred (Hyprland rule), min size 1080×700, scrolls if the
  confirm bar is open on a small height.

## How it gets root data

The GUI runs as `fross`. A small second binary, `optane-cache-helper`, is installed as
`/usr/local/libexec/optane-cache-helper` (root:root 0755) and allowed through one
sudoers drop-in:

```
# /etc/sudoers.d/90-optane-cache-gui
fross ALL=(root) NOPASSWD: /usr/local/libexec/optane-cache-helper
```

The GUI calls `sudo -n /usr/local/libexec/optane-cache-helper <args>`; no password or
FrossKey prompt appears. The helper validates every argument against hard-coded volume
definitions (PARTUUIDs from the unit files), never invokes a shell, and only talks to
`dmsetup`, `smartctl`, `systemctl`, sysfs, `/proc/self/mountinfo` and `statvfs`.

| helper command | effect |
|---|---|
| `status` | JSON snapshot: `Status { timestamp, optane, volumes[] }` |
| `set-mode <volume> <writeback\|writethrough>` | live table reload with the new mode, then rewrite the mode token in `/etc/systemd/system/dm-cache-<volume>.service` and `systemctl daemon-reload` |
| `flush <volume>` | switch policy to `cleaner`, poll dirty blocks every 250 ms until 0 (300 s cap), restore the original `smq` table |
| `deactivate <volume>` | flush (as above), unmount, `dmsetup remove`, fstab → `PARTUUID=<origin>` line, `systemctl disable`, daemon-reload, mount raw HDD; cleans up after itself if a step fails and never removes a device with dirty blocks |
| `activate <volume>` | unmount raw HDD, fstab → cached `/dev/mapper/<vol>-cache` line, `systemctl enable`, start the unit (reuses dm-cache metadata on the Optane), mount; rolls back to the raw mount if the unit fails |
| `candidates` | JSON `DiskChoices { optane_free_bytes, optane_total_bytes, cache_data_bytes, items[] }` — all recognised partitions with state/detail and the largest free gap on the Optane |
| `add-disk <dev>` | attach a partition (`sdc1`): unmount if needed, `sfdisk --append` two partitions from the largest free Optane gap, zero metadata, write unit + fstab, save volume registry, enable/start/mount; full rollback on any failure (partitions, unit, fstab line, registry, dm device, old mount) |
| status file | `service_enabled` (systemctl is-enabled) lets the GUI tell "deactivated by user" from "not assembled in this boot" |
| volume registry | `/var/lib/optane-cache/volumes.json` (root only; seeded with `podaci` + `frossbit` on first read) drives every command and the GUI card list |

`ActionResult { ok, message }` comes back as JSON for every action and is shown as a
toast. Data model and JSON live in `src/model.rs`.

## Files installed on this machine

| Path | What |
|---|---|
| `~/.local/bin/optane-cache-gui` | the GUI binary (29 MB, release) |
| `/usr/local/libexec/optane-cache-helper` | root helper binary |
| `/etc/sudoers.d/90-optane-cache-gui` | NOPASSWD rule for the helper only |
| `~/.local/share/applications/optane-cache.desktop` | launcher entry ("TCache") |
| `~/.local/share/icons/hicolor/scalable/apps/optane-cache.svg` | app icon |
| `~/.config/hypr/hyprland.lua` (appended) | `o.window("^optane-cache$", { float = true, center = true, size = { 1220, 850 } })`; backup in `hyprland.lua.bak.optane-cache` |

## Build from this folder

```sh
cd optane-cache
CARGO_TARGET_DIR=/tmp/opencode/target-optane cargo build --release
# reinstall (needs root for helper + sudoers):
install -m 755 /tmp/opencode/target-optane/release/optane-cache-gui ~/.local/bin/optane-cache-gui
sudo install -o root -g root -m 755 /tmp/opencode/target-optane/release/optane-cache-helper /usr/local/libexec/optane-cache-helper
```

Toolchain: Rust 1.100.1 (Arch `rust`), GPUI 0.3.0 + gpui_platform 0.3.0 (crates.io,
features `wayland`, `x11`), serde/serde_json, libc. GPUI's Linux requirements
(wayland, libxkbcommon, fontconfig, Vulkan loader + NVIDIA ICD) are already installed
on this box.

## Verified on this machine (screenshots above)

- Compiled and launched on Hyprland 0.57 / Wayland with the NVIDIA GTX 1070 (Vulkan);
  window floated at 1220×850 via the Hyprland rule, no GPU or layout errors.
- Live polling: counters and cache usage changed while the app ran; the dirty state
  (284 MB / 4,542 blocks while a 1.5 GB test write was in flight) appeared in the UI.
- `set-mode frossbit writethrough` live: the UI flipped to Write-through and the
  systemd unit line changed to `writethrough`; switching back restored `writeback`.
- `flush frossbit`: 1,701 dirty blocks (106 MB) flushed and policy restored in 21 s;
  a 1.3 GB backlog flushed in 41 s; `dmsetup` dirty counter reached 0 both times.
- `R` key binding wired through GPUI actions (no crash when sent with `wtype r`).
- Desktop file passes `desktop-file-validate`.
- Deactivate → activate cycle live on `frossbit`: deactivate took 6.4 s (flush, unmount,
  device removal, fstab rewrite, raw mount from `/dev/sdb1`, unit disabled) with
  `Models/` still readable; activate took 0.75 s, fstab back to
  `/dev/mapper/frossbit-cache`, unit enabled again, and the cache came back with
  48,977 of 49,760 blocks still resident (warm). `/etc/fstab.optane-cache.orig` was
  written automatically.
- Guide / deactivate-confirm / deactivated-state / Add Disk screenshots were taken
  with a temporary preview env hook that forces the modal open; the hook was removed
  before the final build (`grep -c PREVIEW src/bin/gui.rs` → 0).
- Settings verified: a test file with `poll_secs=1, bench_secs=3,
  confirm_writeback=false, confirm_deactivate=true` was loaded on start (header showed
  "auto refresh 1 s", sparkline "last 48 s", the Settings dialog and the Benchmark
  dialog pre-selected 1 s / 3 s); a preview hook calling the same setters the switches
  use rewrote the file to `poll_secs=5, confirm_deactivate=false` (shown as 5 s in
  header/footer/"last 240 s"). Hooks removed before the final build; the test settings
  file was deleted so defaults are active.
- `podaci` note: a live `activate podaci` attempt unmounted `/mnt/podaci` but then
  `dmsetup create` failed with EBUSY: Docker containers keep bind mounts under
  `/mnt/podaci`, so the old ext4 superblock (and sda1's block-device holder) stays alive
  even after the host mount is gone. The helper rolled back to a raw mount; fstab and
  the enabled unit were restored so `podaci` is again "assembled at next boot". Stop
  those containers (or reboot) to cache it.
- Packaging: `install.sh` builds release binaries and installs the GUI
  (`~/.local/bin/optane-cache-gui`), helper (`/usr/local/libexec/optane-cache-helper`,
  sudo), desktop entry (`~/.local/share/applications/optane-cache.desktop`) and icon
  (`~/.local/share/icons/hicolor/scalable/apps/optane-cache.svg`); overridable dirs
  and `SKIP_HELPER=1` for packaging/tests. Version 0.2.0, shown in Settings →
  Stored settings; `optane-cache-gui --version` prints it.
- **Any SSD/NVMe as cache drive**: the helper prefers an Intel Optane when present
  and otherwise uses whichever disk hosts the registry's cache-data partitions
  (`find_optane` fallback; SMART/temperature/firmware/serial read per block device).
  The UI now says "cache drive"/"SSD" instead of "Optane" in tiles, hints, wizard,
  add-disk dialog and footer. `remove-disk` no longer depends on the Optane model.
- **Uninstall**: `./install.sh --uninstall` removes the GUI binary, desktop entry,
  icon and (with sudo) the helper; it keeps settings, the volume registry, cache
  units, fstab and udev rule so existing cached volumes keep working (the script
  prints the list).
- **VM end-to-end test** (`vm-test.sh`): boots a throwaway Debian 13 cloud VM under
  QEMU/KVM (image cached in `/tmp/tcache-vm`) with a spare 4 GiB NVMe "SSD"
  (`-device nvme`, model "QEMU NVMe Ctrl", not an Optane) and a 1 GiB HDD, then runs
  the real helper inside it: first setup (partition, units, fstab, registry, mount
  through dm-cache), write/read a file, deactivate, activate, reboot, verify the
  cache came back automatically with the file readable, status/check recognize the
  non-Optane NVMe as the cache drive, then remove-disk and verify the slices are
  gone and files still readable. 12/12 checks pass. Needs `qemu-base`, `mtools`,
  `dosfstools`, `/dev/kvm`; the helper's hardcoded `/usr/bin` tool paths are
  symlinked to `/usr/sbin` inside the VM.
- Tests: `cargo test --bin optane-cache-helper` (10 tests: size allocation/parsing,
  dm status parsing, mount blocker text, unit dependency parsing incl. the malformed
  missing-hyphen form, ExecStart partuuids) and `cargo test --bin optane-cache-gui`
  (7 tests: page keys, desktop preference parsers, palettes, old settings defaults,
  bench numbers/records, SMART trend diffs, container hint detection).
- First-setup wizard: `setup-candidates` live returns `nvme1n1` as *in use* (podaci,
  frossbit) and `nvme0n1` as *system disk*, with no targets; `setup` error paths
  verified: in-use cache disk, system disk, non-SSD (`sda`), empty target list. The
  five wizard steps were rendered and checked with a temporary preview hook (fake
  SSD + two HDDs for steps 3–5); the hook was removed before the final build. The
  **success path of `setup` is untested on real hardware** (no spare empty SSD and no
  uncached HDD here) — it is compile- and review-checked only.
- `candidates` on this machine returns Optane free space `0`, `sda1` and `sdb1` as
  `cached`, and `nvme0n1p1..p6` as `system` (the Optane's own partitions are omitted).
  `add-disk` error paths verified: `sda1` → "Already cached as “podaci”",
  `nvme0n1p3` → "System disk — not eligible", unknown devices → "not a recognised
  disk partition".
- Benchmark verified end to end through the GUI state machine (temporary auto-start
  hook used for the screenshots, then removed) and headless:
  `optane-cache-gui --bench frossbit 2` → 883 MB/s sequential read, 115,685 IOPS
  random 4 KiB read, 165 MB/s sequential write, test file removed; and a 3 s GUI run →
  803.5 MB/s, 185,595 IOPS (0.02 ms avg), 156.4 MB/s, all 100% cache hits because the
  512 MiB test file had just been written through the write-back cache.

## Known limits

- Volume definitions (names, PARTUUIDs, mount points) are hard-coded in
  `src/bin/helper.rs` for this machine's `podaci`/`frossbit` setup.
- `flush` and any table reload (mode switch included) reset the dm-cache target
  instance's counters and the `smq` policy hints; cached blocks stay resident, but the
  hit-rate history in the app starts over and the hot set rebuilds.
- `flush` can take a while on large dirty backlogs (writes to the HDD); the helper caps
  the wait at 180 s and then restores `smq` anyway.
- No history is persisted across app restarts (96 s hit-rate ring buffer and benchmark
  history are in memory only; up to 5 benchmark runs per volume).
- Benchmark numbers are for the volume *through the cache*: in write-back mode the
  freshly prepared test file sits on the Optane, so reads mostly hit the cache (the
  "Cache during the pass" column says so). It is not a raw-HDD benchmark — bypassing
  the cache would mean tearing down the dm device. The benchmark writes 512 MiB into
  the volume (deleted at the end; dirty blocks are flushed by dm-cache afterwards) and
  leaves the cache warmer/fuller than before, which can evict older hot data until
  `smq` settles again.
- A running benchmark cannot be paused; Cancel stops it at the next cancellation check
  and removes the test file.
- Deactivate / Activate briefly unmount the volume. If any process holds files or a cwd
  on the mount they fail with a message and leave the system as it was; the helper
  never force-unmounts. `Activate now` on the never-assembled `podaci` card currently
  fails with "could not unmount ..." for that reason (the disk is held by running
  services until the next reboot).
- Deactivating with dirty blocks waits for the flush first (up to 300 s); if the dirty
  backlog cannot be written in time the cache stays active.
- `deactivate`/`activate` rewrite the two fstab lines in place and back up the
  pre-change fstab once to `/etc/fstab.optane-cache.orig` (the state before the app
  existed is still in `/etc/fstab.bak-optane-cache`).
- **Add Disk success path is untested on real hardware**: this machine has no spare
  disk and the Optane is 100% allocated (13.04 GB of 13.41 GB, largest free gap
  0 bytes), so the dialog currently ends in "No disk can be added right now". The
  helper's no-space/cached/system/unknown error paths are verified; the partition,
  unit, fstab, mount and rollback code for an eligible disk has only been checked by
  compilation and review. To add a disk later you must first free Optane space
  (deactivate a volume and repartition the Optane, e.g. shrink `podaci`'s 10 GiB
  slice), then attach the new disk and press Rescan. `add-disk` needs a partition with
  a regular filesystem and a PARTUUID (not a bare whole disk), at least 1.125 GiB of
  contiguous free Optane space, and a filesystem the kernel can mount via fstab.
- The Add Disk dialog's "Cached"/"System disk" rows are informational; only
  Available / Will unmount rows can be selected.
- UI clicks were exercised indirectly through the helper commands (same code path the
  buttons call); I could not synthesize real pointer clicks on this Wayland session, so
  the click handlers themselves were not clicked by a robot.
