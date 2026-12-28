# TCache (formerly TierCache / Optane Cache) — development notes

> Renamed TierCache -> TCache on 2026-12-28 (previously Optane Cache), folder
> /mnt/podaci/Projects/tcache. All CLI and user-facing slugs are now tcache:
> binaries `tcache` (GUI/CLI, `--version`, `--bench`) and `tcache-helper`,
> `/usr/local/libexec/tcache-helper`, `~/.config/tcache`, `/var/lib/tcache/volumes.json`,
> `/etc/sudoers.d/90-tcache`, `/etc/udev/rules.d/90-tcache-ignore.rules`, desktop/icon
> `tcache.*`, app_id `tcache`, new partition labels `tcache-meta-*` / `tcache-data-*`.
> Legacy config/state paths, partition labels, old helper path and old JSON field
> names are still read for existing installs; install.sh installs helper + sudoers
> rule and removes old-named app/helper files.

# Optane M10 16GB as a PrimoCache-style cache on AMD Linux (2 HDDs, 1 Optane)

## Hardware findings

- Intel Optane Memory M10 16GB, `MEMPEK1J016GA`, fw `K4110440`, serial `BTBT83321ABK016N`,
  PCI `8086:2522` at `04:00.0` - an ordinary NVMe 1.2 SSD on PCIe 3.0 x2.
- No Intel lock: the stock `nvme` driver runs it on the Ryzen 7 5700X at full speed
  (914 MB/s sequential read). SMART PASSED, 13% life used, 49.4 TB written, 28,105
  power-on hours, 0 media/integrity errors, ~55 C.
- The disk previously held a dead bcachefs filesystem (members: this Optane partition,
  `sdb1`, `nvme0n1p1`; both other members since reformatted). No Intel RST metadata.
- Intel's RST Optane caching is Windows-only. Linux equivalent used here: in-kernel
  **dm-cache** (block-level, persistent, write-back, no filesystem conversion of the HDDs).

## Layout: one Optane split across two cached HDDs

dm-cache needs one metadata device + one cache-data device per cached volume, so the
Optane is split; the two volumes share the drive's capacity but not a dynamic pool.

| Optane partition | Size | Role | PARTUUID |
|---|---|---|---|
| `nvme1n1p1` | 256 MiB | root `podaci-cache` metadata | `a8e7ea3b-ce80-49e1-b079-9dcd293af8a6` |
| `nvme1n1p2` | 10 GiB | `podaci-cache` data | `37349d2e-c366-4cda-9d7f-82a4880df6d8` |
| `nvme1n1p3` | 128 MiB | `frossbit-cache` metadata | `8cca02ae-77f0-4c06-ac46-b9fc22c12f0f` |
| `nvme1n1p4` | 3.04 GiB | `frossbit-cache` data | `7f61f051-f6d1-40e8-b13c-48982710b8b9` |

| dm device | Origin | Mount | Table (sectors, 64 KiB blocks, write-back, metadata2, smq) |
|---|---|---|---|
| `/dev/mapper/podaci-cache` | `sda1` `cc6fc73f-0e92-4e3f-a330-388883b75c50` (2 TB, 1.6 TB used) | `/mnt/podaci` | `0 3907022543 cache <p1> <p2> <sda1> 128 2 writeback metadata2 smq 0` |
| `/dev/mapper/frossbit-cache` | `sdb1` `cf57e6d4-e08a-4604-9e38-76be4811cef3` (1 TB, 12 GB used) | `/mnt/frossbit` | `0 1953521664 cache <p3> <p4> <sdb1> 128 2 writeback metadata2 smq 0` |

Installed files:

- `/etc/systemd/system/dm-cache-podaci.service`, `/etc/systemd/system/dm-cache-frossbit.service`
  - oneshot, ordered after the 3 backing `.device` units and before `local-fs-pre.target`;
    `dmsetup create <name>-cache ...`; enabled into `local-fs.target.wants`.
- `/etc/fstab`: both mounts now use `/dev/mapper/<name>-cache` with
  `x-systemd.requires=dm-cache-<name>.service`; original in `/etc/fstab.bak-optane-cache`.
- `/etc/udev/rules.d/90-optane-cache-ignore.rules`: `UDISKS_IGNORE=1` on `sda1`, `sdb1`
  and `nvme1n1p1..p4` so no desktop automounter mounts the raw origin next to the cache.
- Copies of the units and rule are in this folder; `verify-cache.sh` checks both.

## Current state

- **frossbit: ACTIVE now** (was not busy, so it was switched live):
  `/mnt/frossbit` is mounted from `/dev/mapper/frossbit-cache`; same ext4 UUID
  `9e1d9ad3-...`; `Models/` reads fine; 64 MiB write + read-back sha256 matched.
- **podaci: configured, waiting for reboot.** This kernel (7.3) opens dm-cache's origin
  with a block-device holder, so creating the table while `/dev/sda1` is mounted fails
  with `Device or resource busy`. `/mnt/podaci` is held by `immich_postgres` and by
  agent/MCP helper processes whose cwd is `/mnt/podaci/Projects/...`.
  After the next reboot the service creates the device before fstab mounts it.

## Measured on the live frossbit cache

- Random 4 KiB O_DIRECT reads over 2 GiB of a model blob (`Models/...faster-whisper...`):
  cold ~150-200 IOPS (~5-7 ms avg), warming over repeated passes to ~490-550 IOPS
  (~2 ms) after ~10 passes. `smq` promotes blocks gradually (hot blocks only).
- Sequential O_DIRECT read of a 768 MiB blob: 159 MB/s, 153 MB/s, 273 MB/s on the 3rd
  pass - sequential scans warm up slowly; the cache is aimed at hot/repeated data.
- Cache counters move as expected (`dmsetup status frossbit-cache`).

## Desktop app (Rust + GPUI)

The GUI lives in `optane-cache/` (see `optane-cache/README.md`), screenshots in
`optane-cache/screenshots/`. Installed: `~/.local/bin/optane-cache-gui`,
`/usr/local/libexec/optane-cache-helper`, `/etc/sudoers.d/90-optane-cache-gui`,
`~/.local/share/applications/optane-cache.desktop`, icon in
`~/.local/share/icons/hicolor/scalable/apps/optane-cache.svg`, and a float/center
window rule at the end of `~/.config/hypr/hyprland.lua` (backup
`hyprland.lua.bak.optane-cache`). It polls both caches every 2 s and can switch
write-back/write-through live (persisted into the systemd unit) and flush dirty blocks.
Each active volume card also has a **Benchmark** button: three O_DIRECT passes
(sequential read, random 4 KiB read, sequential write) on a temporary 512 MiB file,
with cache hit deltas per pass; headless equivalent:
`optane-cache-gui --bench frossbit 5`.
Action buttons carry inline SVG icons (gauge = Benchmark, download = Flush, power =
Deactivate, lightning = Activate, book = Guide, rotate = Refresh).
Each active card has a **Deactivate** button (with confirmation) that flushes dirty
blocks, unmounts, removes the dm device, rewrites fstab to the raw PARTUUID mount,
disables the boot unit and mounts the HDD directly; the card then offers **Activate
cache**, which rebuilds the dm device from the metadata kept on the Optane and mounts
through it again warm (~1 s). Helper commands: `deactivate <vol>`, `activate <vol>`.
The **Guide** page (and *Help center*, which opens the Recovery tab) shows three in-app help tabs: First setup, Deactivate /
activate, Recovery & tips. `/etc/fstab.optane-cache.orig` keeps a pre-change fstab.
Verified live on frossbit: deactivate 6.4 s (raw `/dev/sdb1` mount, unit disabled),
activate 0.75 s (cache mounted again, 48,977/49,760 blocks still resident).

**Add Disk**: Dashboard header button "Add disk" (beside Refresh) -> `optane-cache-helper candidates` lists every
recognised partition (Available / Will unmount / Cached / System disk / Not eligible)
and the Optane's largest free gap; picking an eligible partition and pressing
"Add & cache" runs `add-disk <dev>` (unmount, append 128 MiB meta + data partition
from the free gap, zero meta, write unit + fstab, register in
`/var/lib/optane-cache/volumes.json`, start + mount, rollback on failure). Volumes
are now loaded from that JSON registry, so added disks become additional cards
(accent palette cycles). On this machine the Optane is fully allocated
(13.04 GB of 13.41 GB, 0 free), so the dialog correctly reports "No disk can be added
right now"; `add-disk` error paths (already cached / system disk / unknown) verified,
success path untested. Wrapped flex text now has `min_w(px(0.))` (confirm-dialog
overflow fixed).

**Flat theme**: no gradients, no full circles/pills. Flat `#0d1117` background, solid
amber/teal accents (primary buttons flat amber with darker hover/press), squircle-style
radii (cards 20, modals 22, stat tiles 16, inner panels 12-14, buttons 10, chips 6-7);
status dots, step markers, checkboxes and toasts are rounded squares; progress bars use
2-3 px corners. `grep -c linear_gradient src/bin/gui.rs` = 0, `rounded_full` = 0.

**Settings page** (sidebar item "Settings"): refresh interval 1/2/5/10 s (drives the
polling loop; header, footer, sparkline window follow), benchmark default pass
3/5/10 s (pre-selected in the Benchmark dialog), confirmation switches for
write-back and deactivate, reset-to-defaults, and the JSON path
`~/.config/optane-cache/settings.json` (user-only; saved automatically, invalid values
fall back to 2 s / 5 s / both prompts on).

**podaci finding**: a live `activate podaci` unmounted `/mnt/podaci` but
`dmsetup create` still got EBUSY because Docker containers hold bind mounts under
`/mnt/podaci` (44 references: immich, firecrawl, ...), keeping the old ext4 superblock
and sda1's block-device holder alive. Helper rolled back to a raw mount; fstab
(`/dev/mapper/podaci-cache ... requires dm-cache-podaci.service`) and the enabled unit
were restored, so podaci is "pending next boot" again. To cache it live, stop those
containers first and press Activate cache; otherwise reboot.

## Rollback / removal

Per volume: unmount the mount, `sudo dmsetup remove <name>-cache` (dirty cache blocks are
flushed to the HDD; origin data is always there), then restore `/etc/fstab.bak-optane-cache`,
`systemctl disable dm-cache-<name>.service`, remove unit, `systemctl daemon-reload`.
To re-split the Optane later: remove both dm devices (flush), repartition, recreate
metadata (dm-cache formats blank metadata itself) - the cache is always cold-rebuildable.

## Risks / limits

- Write-back: recently written blocks live only on the Optane until flushed/written back.
  If the Optane fails, dirty blocks are lost and the ext4 on the HDD may be inconsistent.
  Optane is healthy but used (28k hours). Replace `writeback` with `writethrough` in a
  unit, `daemon-reload`, remove + restart the dm device to trade write speed for safety.
- 10 GiB cache vs 1.6 TB working set (`podaci`) and 3.04 GiB vs 12 GB (`frossbit`):
  only the hot subset fits; smq is adaptive and prefers repeated/hot blocks.
- `sda1`'s last 79 sectors are not a multiple of 64 KiB and pass straight through.
- sdb is 98% empty (12 GB of models, likely HuggingFace cache), so its 3 GiB slice mostly
  shows benefit once more data lives there; rebalance partition sizes if needed.


## Unslop polish pass (light slop, polish mode)

Direction: product = instrument panel for the two Optane dm-cache volumes; character =
calm, exact, quietly warm; world = bench instrument at night (ink ramp, mono readouts,
one amber lamp); moments = per-volume read-hit-rate history chart + big mono live
figures; signature = rounded-square status lamp beside each volume name, same meter
style everywhere.

Passes applied in `src/bin/gui.rs`: 4px spacing grid; ink ramp palette (#0b0d14 bg,
#11141c card, #1a1e28 raised, text #eef0f5/#a3a9b8/#7a8296, toned green #4cc38a / red
#e5484d); accent rationed (card top strips and tinted active-tab fills removed, active
= raised surface + hairline, stat tiles numbers-only, amber only primary action /
logo / dirty warning, volume hue only on lamp + sparkline + slice bar); icons stroke
1.5 at 16px (buttons) / 18px (tiles); copy in sentence case ("Add disk"), missing-card
text two sentences, footer deduplicated; type 7 sizes (12/13/14/16/18/22/32) and
weights 400/500/600 with figures at 500; GiB/MiB/KiB units (fmt_bytes/fmt_mb) and
1-decimal percentages; radii 4/6/10/12/16/20; hit-rate history is a 64px chart with a
baseline hairline and -96 s / -48 s / now ticks; settings dialog subtitle constrained so
the close button stays inside. No generated images. Token counts after the pass:
text sizes 7, icon strokes all 1.5, gallons of gradient 0, rounded_full 0,
preview hooks 0. Screenshots updated: dashboard.png, add_disk.png (other modal shots
predate the pass).


## Sidebar & pages (layout)

Left sidebar 228 px (`render_sidebar`), bg SURFACE, right border BORDER_SOFT, brand
row (logo tile + "Optane Cache" / "dm-cache manager"), three groups (`sidebar_group`,
12 px semibold TEXT_3 label, 34 px rows, 18 px 1.5-stroke icons):

- CACHE: Dashboard (gauge), Disks (hdd)
- SYSTEM: Settings (sliders)
- SUPPORT pinned at the bottom above the live block (flex_1 spacer): First setup
  (list-checks), Activate & deactivate (power), Recovery & tips (circle-help) - the
  former Guide tabs, now three separate pages (`Page::Guide(GuideTab::Setup | Control
  | Recovery)`) with their own sidebar rows; no tab bar any more
- No Add disk / Benchmark / First setup items: Add disk is the amber primary in the
  Dashboard header beside Refresh; Benchmark is only on each active volume card
  (modal); First setup is a popup modal that opens by itself on first run while
  `volumes` is empty (and is never reachable from the sidebar).

`enum Page { Dashboard, Disks, Guide, Help, Settings }`; sidebar items call
`go_page(Page, cx)` and switch the main view, they never open popups:
- Dashboard: overview + cards; header adds the Add disk button.
- Disks: page fed by helper `disks` (`DiskReport { disks: Vec<DiskInfo>,
  optane_free_bytes }`): helper runs `lsblk -J -b -o NAME,TYPE,SIZE,MODEL,SERIAL,
  ROTA,TRAN,MOUNTPOINT,FSTYPE,LABEL,PARTLABEL` plus per-disk `smartctl -j -H -A -i`
  (non-zero exit ignored because smartctl bit-masks warnings; ATA attrs 5/9/197/198,
  NVMe percentage_used/media_errors), roles: cache (Optane) / data / system;
  partition roles: cached (matched via origin_partuuid, dm_name check for "through
  cache"), cache-meta / cache-data (PARTLABEL optane-meta-* / optane-cache-*), data,
  system, other, empty. Free space: statvfs for mounted, `tune2fs -l` (Block
  count/Free blocks/Block size) for unmounted ext2/3/4. Cache partitions ignore
  lsblk's duplicated dm child mount. GUI fetches `disks` when opening the page and on
  Refresh (R) while on it.
- Guide pages: `render_guide_page` renders one of `guide_setup` / `guide_control` /
  `guide_recovery` inside a 820 px card with no tabs; sidebar rows under SUPPORT are
  First setup / Activate & deactivate / Recovery & tips (old Guide + Help center items
  and `ICON_BOOK` removed). Page titles First setup / Activate & deactivate / Recovery
  & tips with subtitles "What the cache does and how it works" / "Turning the cache
  on or off, and adding another disk" / "What to do if something goes wrong". Content
  is plain language for non-technical users: no hardware model, no disk/partition/
  volume names, no UUIDs, no command lines. Technical notes stay in this file and
  README.
- Settings: `render_settings_modal` became `render_settings_page` (sections only, no
  overlay/header/Done button); `settings_open` bool replaced by `page`.
- Popups/dialogs (overlays over the current page): Benchmark, confirm/write-back,
  deactivate confirm, Add disk, and the First setup wizard (`render_setup_wizard`
  keeps its `overlay(dialog)`; `maybe_auto_wizard` sets `wizard = Some(fresh_wizard())`
  only when the first status has no volumes; Close/Done just clear `wizard`).
- Stat tile "Cache in use" was 22 px in the first sidebar pass; tiles now 18 px and
  the tile shows `2.99 / 13.04` with "GiB in use" in the sub line (removed unused
  `fmt_gb_number`).

## Inline controls focusable + install.sh --uninstall

Inline custom controls wrapped with `with_focus` (map gained static set-confirm-wb /
set-confirm-deact and tuple bases stop-blockers-button, remove-disk-button,
stop-deact-button, confirm-wb, cancel-wb, disk-row, wiz-cache, wiz-target): the
missing-card link rows, write-back confirm buttons, disk rows, wizard option cards,
settings toggle rows and accent swatches are now Tab stops with focus rings; Enter
activates them (verified: Tab to "Ask before turning write-back on", Enter flipped
confirm_writeback to false in settings.json). Auto-scroll of the focused control into
view is NOT implemented (GPUI has no scroll-to-focused helper; main scroll stays put).
install.sh `--uninstall` removes GUI, desktop entry, icon, helper (sudo) and prints
what is kept (settings, registry, units, fstab, udev, sudoers); tested in temp dirs.
Repo pushed to GitHub.

## Renamed TierCache -> TCache

Display/brand strings, window title, desktop entry Name, Cargo package (name `tcache`,
binaries still `optane-cache-gui`/`optane-cache-helper`), helper unit description and
VM test labels/prefix now use TCache. Folder moved to /mnt/podaci/Projects/tcache.
Internal slugs (config dir, helper path, sudoers/udev filenames, app_id) unchanged.
Screenshot dashboard.png recaptured with the TCache brand.

## Active segmented tab contrast (light theme)

`mode_tab` active style changed from `bg(surface_2)` + `hover_border` (nearly
invisible on light theme) to `bg(accent_tint)` + `text(accent_text)` + border
`accent_border`; inactive tabs get a transparent 1px border so active/inactive sizes
match. Applies to every segmented control (cache mode Write-back/Write-through,
theme tabs, poll/bench tabs, guide tabs). Keyboard focus ring still overrides the
border with accent. Verified with light+teal settings in headless sway; dashboard.png
refreshed.

## Customizable keyboard shortcuts

- Settings.shortcuts: BTreeMap<String,String> (action key -> keystroke string, serde
  default empty = defaults). SHORTCUTS table (11 entries): refresh r, toggle_sidebar
  ctrl-b, go_dashboard..go_settings ctrl-1..8, close_overlay escape. Tab/Shift+Tab
  stay fixed (focus).
- `shortcut_bindings(cx, shortcuts)` builds KeyBindings via `KeyBinding::load` (runtime
  string; invalid saved stroke falls back to default), `apply_shortcut_bindings`
  clears + rebinds; called from main after view creation and from `rebind_shortcuts`
  via `cx.defer` after capture/reset (so action dispatch uses the new map next tick).
  Old hardcoded bind_keys in main removed.
- Capture: `capture_shortcut: Option<&'static str>`; App::intercept_keystrokes
  registered in main (Subscription kept in CacheApp.key_interceptor) calls
  `handle_capture_shortcut`; while capturing, modifier-only strokes are swallowed,
  the next stroke is uppercased/lowercased/unparsed (OperatingSystem::Linux), saved,
  conflict with another action swaps the two bindings, toast, rebind, returns true ->
  interceptor stops propagation so the old bound action does not fire. Tab/Shift+Tab
  are rejected with a toast. Clicking the chip again cancels capture. Reset defaults
  clears the map and rebinds.
- Settings UI: 11 rows (label left, key chip right, id ("shortcut-key", i) wrapped
  with_focus, Enter starts capture); "Press a key…" chip in accent tint; hint line
  explains swap/cancel/reset. Guide Recovery & tips bullet updated.
- Verified in headless sway with wtype: Ctrl+8 → Settings, Tab x21 → first shortcut
  chip, Enter → capture, `f` → settings.json {"refresh":"f"}; Tab x3, Enter, `d` →
  {"go_disks":"d","refresh":"f"}; pressing `d` opened Disks (last_page disks).
  Tests 8 GUI + 10 helper pass.

## Keyboard focus / Tab order

- `FOCUS_MAP` thread-local: `init_focus_map(cx)` in `CacheApp::new` creates one
  FocusHandle per focusable id (38 static ids + 13 tuple bases x indices 0..=40, e.g.
  "mode-wb-3", "smart-test-12"). `with_focus(el, key, enabled)` is called inside the
  helper constructors (`sidebar_item`, `sidebar_toggle`, `mode_tab`, `primary_button`,
  `secondary_button`, `secondary_button_small`, `primary_button_enabled`,
  `primary_button_small`, `danger_button`, `close_x_button`, `quiet_button`): looks up
  the handle, clones it with `.tab_stop(true)` (GPUI only honours the handle's own
  tab_stop, not the element flag, when an explicit tracked handle is used), then
  `.track_focus(&fh).focus(|s| s.border_1().border_color(accent))`. No call sites had
  to change. GPUI already synthesizes ClickEvent::Keyboard on Enter/Space for focused
  click listeners, so keyboard activation came for free.
- `FOCUS_ALLOWED` thread-local: `render()` sets it false while any dialog/modal is
  open (wizard, add-disk, benchmark, confirmations, remove/stop dialogs) before
  building sidebar/header/body, then true before rendering the modal children, so
  background controls are not tab stops while a dialog is up.
- Actions `FocusNext` / `FocusPrev` bound to `tab` / `shift-tab`; handlers use
  `cx.defer(|cx| active_window().update(... window.focus_next/prev(cx)))` — calling
  window.update directly inside the action handler did not run the closure (re-entrant
  during key dispatch). `CloseOverlay` on Esc already existed.
- Verified in headless sway with `wtype -s 120`: Tab 1..4 reaches sidebar rows (accent
  ring visible on the active row), Enter on "Activity" navigated and persisted
  `last_page: activity`; Tab x11 focused Refresh with ring; Enter on Add disk opened
  the modal, Tab focused its X close button with ring. Needs `-s 120` delay for GPUI
  to receive synthesized keys.
- Coverage limit: inline custom rows keep their own `.id(...)` and were not wrapped
  (wizard option cards `wiz-cache`/`wiz-target`, add-disk `disk-row`, settings toggle
  rows and accent swatches `set-accent`, inline links `remove-disk-button`,
  `stop-blockers-button`, `stop-deact-button`, write-back confirm cancel/confirm).
  They are still mouse-only. Tests: 7 GUI + 10 helper pass; clean build installed and
  running.

## Generalized cache drive (any SSD/NVMe)

- `find_optane()` now first looks for an Optane model as before, then falls back to
  the disk of the first registry volume's cache-data partition (derives nvme ctrl
  from the block name when NVMe, reads model from /sys/class/nvme/<ctrl>/model or
  `disk_model`, SATA falls back to /sys/class/block/<disk>/device/model; empty model+
  empty ctrl is skipped). `collect_optane()` reads capacity from the block device,
  firmware/serial/pcie from the nvme ctrl when present, else sysfs device
  serial/rev; SMART via `smartctl -j -a /dev/<block>` (works for NVMe namespace and
  SATA); cache_data_bytes unchanged. This automatically generalizes free-space
  (add-disk), Disks page `cache` role, Health "Cache drive" row, status tile.
- GUI wording: "Optane" replaced with "cache drive"/"SSD"/"cache" in visible strings
  (stat tile "Cache drive", hints, wizard, add-disk dialog, footer now
  "<model> · firmware ... · link ..." with model included). Internal names, unit
  names, paths, config dir unchanged.
- VM test extended: stage 2 runs `helper check`; new checks `"model":"QEMU NVMe Ctrl"`
  and `"name":"Cache drive"` -> 12/12 pass. Live check on host unchanged
  (INTEL MEMPEK1J016GA, 18 ok / 2 warn / 0 fail). Tests 10 + 7 pass.

## VM end-to-end test + follow-ups

- Installed system packages for the test: `qemu-base`, `mtools`. `vm-test.sh`
  downloads Debian 13 genericcloud (326M) into `$VM_DIR` (/tmp/tcache-vm), builds
  a NoCloud seed FAT image (label cidata) with the helper (base64) and two stage
  scripts, attaches a 4 GiB NVMe (`-device nvme,drive=ssd`) and a 1 GiB virtio HDD,
  boots with `-nic user`, console on ttyS0.
  Stage 1: symlink Debian /usr/sbin tools into /usr/bin (helper hardcodes Arch
  paths), format vdc1 ext4, run `setup /dev/nvme0n1 /dev/vdc1 1024`, verify
  mount/mapper/file, deactivate, activate, install vm-stage2.service and reboot.
  Stage 2 (after boot): wait for /mnt/vmdata mounted through
  /dev/mapper/vmdata-cache, verify status + file, deactivate, `remove-disk vmdata`,
  check slices/unit/fstab/registry, poweroff. Result: 10/10 checks pass. remove-disk
  no longer requires `find_optane()` (checks partitions share one cache disk
  different from the origin), so it also works with non-Optane cache SSDs.
- Follow-up UX: `notify-send -a TCache -u critical` on SMART worsening (plus
  toast + Activity); container detection covers Podman too
  (`container_blockers_using`), `mount_busy_detail` names Docker/Podman separately,
  `stop_container_blockers` stops both; new helper `stop-blockers-deactivate` and GUI
  `deactivate_hint` + "Stop containers & deactivate…" + generalized stop confirm
  modal (stop_confirm: Option<(idx, bool deactivates)>). Tests: helper 10, GUI 7.
  Live refusal paths checked (unknown id, active frossbit); real stop/deactivate was
  not executed against real containers. Keyboard focus rings/Tab order still NOT
  implemented. Real reboot check of podaci still pending (user action).

## Quick wins + real value batch (after TCache rename)

- git repo initialised (`main`, commit "TCache 0.2.0", tag v0.2.0) before this batch.
- Helper `unit_device_deps` / `unit_exec_partuuids`: parse Requires=/After= device
  tokens (`\x2d` unescaped; only `dev-disk-by-partuuid-<36 char uuid>.device` is valid,
  anything else is reported malformed) and ExecStart `/dev/disk/by-partuuid/...`
  paths; `collect_check` adds "<vol>: boot unit devices" ok/fail row. Tests cover the
  good form and the missing-hyphen form that broke podaci at boot.
- Model `DiskInfo` gained raw counters `reallocated_sectors`, `pending_sectors`,
  `uncorrectable_sectors`, `media_errors` (serde default 0); `smart_health` returns
  them as `[u64;4]`. GUI `smart_seen: HashMap<dev,[u64;4]>`; after each `fetch_disks`
  `note_smart_trends` compares and shows an error toast + Activity log line when any
  counter increases; pure `smart_diffs` unit tested.
- Helper `stop-blockers-activate <vol>`: if already active returns ok; collects
  `docker_blockers`, `docker stop -t 10 <names>`, then re-checks `process_blockers`
  and refuses naming remaining host processes, else runs `activate` and prefixes the
  message with the stopped containers. Tested live only for refusal paths (active
  frossbit, unknown id); the docker-stop success path was not run (would stop the
  user's containers). GUI: `activate_hint: Vec<Option<String>>` set when activate
  fails with a message containing "Docker container"; missing card then shows the
  hint row + "Stop containers & activate…" link (`stop_confirm`), new
  `render_stop_modal` (confirm clears hint and runs the helper); hint/modal layout
  verified with a hooked preview that fakes the status and pauses polling.
- Diagnostics: Health header "Copy diagnostics" button builds pretty JSON (app,
  version, generated_at, settings, status, check, disks, benchmarks) and writes it
  with `cx.write_to_clipboard(ClipboardItem::new_string(..))`, toast with KiB size.
  Not clipboard-verified (headless), code compiled.
- Guide refresh: Activate & deactivate gained step 4 "Removing a disk from the cache";
  Recovery & tips gained a Health/Activity/SMART self-test bullet. All plain language.
- Screenshots added: health.png (18 ok / 2 warn), activate_blocked.png (hooked),
  stop_confirm.png (hooked), smart_alert.png (hooked toast). Tests: helper 10, GUI 6.
- Not done from the list: VM test of setup/remove-disk success paths (qemu is not
  installed on this machine).

## Activity moved to its own page

`Page::Activity` ("activity"), sidebar CACHE row after Disks with ICON_HISTORY
(clock/history icon), header "Activity / Actions from this session, newest first",
`render_activity_page` (summary count + note "kept in memory for this app session
only", full list of up to 30 entries with dividers, empty state). Dashboard no longer
calls `render_activity`. Shortcuts renumbered: Ctrl+1..8 = Dashboard, Disks, Activity,
First setup, Activate & deactivate, Recovery & tips, Health, Settings (GoActivity
action); Settings shortcut list and Recovery & tips bullet updated. Verified via
hooked preview (light+teal, fake entries) then clean build reinstalled/relaunched;
screenshots activity.png + dashboard.png refreshed.

## SMART self-test action

- `CheckItem` gained `device: String` (serde default); `collect_check` adds a
  "SMART test: <model>" row for disks exposing `ata_smart_data` (sda, sdb here) with
  status ok/warn/fail/run. `smart_test_info` parses `smartctl -j -a`: in-progress when
  `self_test.status.value == 15` or string contains "in progress" (uses
  `polling_minutes.extended` for the total), otherwise the newest
  `ata_smart_self_test_log.standard.table[0]` (type, status, passed, lifetime_hours,
  lba). NVMe drives have no self-test log here, so no row.
- Helper `smart-test <disk>`: alnum device name, must be a whole disk known to
  `collect_disks`, must be `transport == "sata"`, then `smartctl -t long /dev/<disk>`.
  Refusal paths tested live (unknown disk, nvme0n1 not sata, invalid characters);
  a real long test was NOT started from here.
- GUI Health page: RUN chip (neutral), trailing "Run long test" button
  (`secondary_button_small`, id ("smart-test", row)) disabled while starting or while
  the row is already RUN; `start_smart_test` runs the action, toasts the message and
  re-fetches `check`. Dashboard warning banner now has the advice line and an
  "Open Health" button next to "Open Disks".
- Verified with hooked preview (light+teal): 15 ok / 3 warnings / 0 failed rows
  including both SMART test rows with last short test / "No self-test recorded yet";
  clean build reinstalled and relaunched, tests 8 + 5 pass.

## Batch: prefs, health, remove-disk, bench history, shortcuts, packaging, tests

- Live theme watch: `watch_system_theme` from the poll loop every 5 s when
  `theme == System`; re-applies the palette only when the desktop preference flips.
  Pure parsers `parse_gsettings_scheme` / `parse_portal_scheme` are unit-tested.
- Settings additions (all `#[serde(default)]`): `sidebar_compact`, `last_page`,
  `window_w`, `window_h`. `go_page` stores `last_page`; `toggle_sidebar` stores
  `sidebar_compact`; `render()` records the viewport size (debounced 700 ms) straight
  via `save_settings`; `main()` opens the window at the saved size (min 1080x700).
  `CacheApp::new` starts on `page_from_key(last_page)` with the saved compact state.
  Verified in headless sway with a temp XDG_CONFIG_HOME: settings.json got
  `{"last_page":"health","sidebar_compact":true,"window_w":1220,"window_h":1000}`,
  relaunch restored Health + compact, `wtype` Ctrl+2 wrote `"last_page":"disks"`,
  Ctrl+B wrote `"sidebar_compact":false`.
- Helper `remove-disk <id>`: refuses if dm device exists; needs unit file to resolve
  meta partition via partuuid tokens (size <= 1 GiB); `fstab_set_mount(false)`,
  disable + remove unit, `sfdisk --force --delete <disk> <data_pno> <meta_pno>`,
  udevadm settle, rewrite volumes.json. IMPORTANT: during testing I accidentally ran
  it for real on podaci (it was inactive so it executed): fstab/unit/registry were
  removed and the kernel partition nodes dropped, but the first implementation used
  a BLKPG ioctl that left GPT untouched so the partitions came back. Restored
  podaci: fstab cached line from the backup, unit regenerated from the frossbit
  template (same partuuids/sectors, enabled), volumes.json entry re-added; check
  reports 14 ok / 2 warn / 0 fail. The ioctl code was replaced with sfdisk --delete
  (GPT + kernel updated); only refusal paths (frossbit active, unknown id) re-tested.
- Helper `check` → CheckReport{items[{name,status,detail}],ok,warn,fail}: helper/sudoers/
  udev files, cache drive + free gap, SMART per disk (reuses collect_disks), per volume
  slices via unit partuuids, boot unit present/enabled, fstab source vs enabled,
  dm/mount state. GUI `Page::Health` + `render_health_page`, sidebar SYSTEM "Health"
  (heart-pulse icon), Ctrl+6, fetched on open/every 30 s/Refresh.
- Remove-disk UI: "Remove from cache…" text button on missing/deactivated cards
  (`request_remove` → `remove_confirm`), `render_remove_modal` (danger_button red,
  Cancel, X), `confirm_remove` runs helper and refreshes. Refuses while assembled.
- Shortcuts: actions GoDashboard/GoDisks/GoGuideSetup/GoGuideControl/GoGuideRecovery/
  GoHealth/GoSettings/CloseOverlay bound to ctrl-1..7 / escape in main; nav actions
  call go_page which closes overlays first; close_overlay skips busy wizard/add-disk/
  bench. Real focus rings were NOT implemented (needs per-item FocusHandle + tab
  stops); listed in Settings → Keyboard shortcuts and Recovery & tips.
- Benchmark history: `BenchRecord{volume,at,mode,duration_s,seq_read_mbs,
  rand_read_iops,seq_write_mbs}` in `~/.config/optane-cache/benchmarks.json`, saved at
  run completion (max 20 per volume), numbers parsed from phase `main` strings by
  `parse_leading_num`. Modal shows newest 5 with mode chip and "vs older run" deltas.
- Packaging: `install.sh` (env-overridable BIN_DIR/HELPER_PATH/APP_DIR/ICON_DIR/
  SUDO/CARGO_TARGET_DIR/SKIP_HELPER), `packaging/optane-cache.desktop.in` (__EXEC__
  substituted), `packaging/optane-cache.svg`; version bumped to 0.2.0, Settings
  shows it, `--version` prints it. Script tested into /tmp/opencode/pkg with SUDO=env,
  then desktop entry + icon installed for real with SKIP_HELPER=1.
- Tests: helper 8 (allocate_data_sectors/parse_sizes extracted from setup, dm status,
  parse_pair, first_line/slugify, busy detail empty path), gui 5. All pass.

## Health banner, activity log, blockers, flush progress

- Helper `mount_busy_detail(mount)`: used in every "could not unmount" message
  (deactivate, activate, add-disk, setup). `docker_blockers` runs `docker ps -q` then
  one `docker inspect --format '{{.Name}}|{{range .Mounts}}{{.Source}} {{end}}'` for
  all ids and lists containers with a Source equal to or under the mount;
  `process_blockers` scans `/proc/<pid>/cwd` and `/proc/<pid>/fd/*` for paths under
  the mount (skips self, root can read all), returns total + up to four
  "comm (pid)" labels. Verified live on podaci: "Docker containers: immich_server,
  immich_postgres, coding-tool-mcp-coding-tools-mcp-1; 27 processes: npm exec (874656),
  ... +23 more" (~2.7 s on the error path only).
- Dashboard SMART banner: GUI calls `maybe_fetch_disks` from the poll loop (first
  status, then at most every 30 s; `disks_fetched: Option<Instant>`) and on Refresh;
  `disk_warning()` scans `DiskReport.disks` for health "failed" or `health_detail`
  parts containing "sectors"/"media errors"; `render_disk_warning` shows an
  accent-tinted banner (red when failed) under the overview tiles with an
  "Open Disks" quiet button. Live on this machine it shows the Seagate's 8
  reallocated / 8 pending / 8 uncorrectable sectors.
- Activity log: `LogEntry { time, kind, text }`, `log: VecDeque` (max 30, newest
  first), `push_log()` called from `show_toast` (all helper action results) and from
  the wizard run result; `render_activity` puts a "Recent activity" card under the
  volume cards on the Dashboard (last 8 entries: monospace time, green/red dot,
  message; empty state line otherwise). Session-only, not persisted.
- Flush progress: `busy_dirty_start: Vec<Option<u64>>` captured at the start of
  request_flush/request_deactivate; `render_volume_active` reads the live
  `dirty_bytes` from the regular status poll while the busy label starts with
  "Flushing" and shows "Flushing… 96.0 MiB left · 62% written" (or "Flushing before
  detaching…") plus a thin `usage_bar` of done/total; cleared on completion.
- Verified in headless sway with hooked preview modes (demo logs, fake dirty bytes
  pinned by slowing the poll interval, real SMART banner) and then the clean build
  was installed/relaunched (user's own settings.json now light + teal, loaded fine;
  0 preview references). Dashboard screenshot updated.

## Theme + accent colour

- `ThemeMode { System, Light, Dark }` and `AccentChoice { Amber, Teal, Blue, Violet,
  Green }` (serde lowercase) added to `Settings` with `#[serde(default)]` so old
  `settings.json` files still load (defaults: system, amber). `reset_settings` resets
  both; `set_theme` / `set_accent` call `after_settings_change`, which now runs
  `apply_theme` before saving.
- Palette: one `Palette` struct (u32 fields for bg/surfaces/borders/texts/accents/
  teal/green/red/tints/hover/press/chip/overlay/knob/logo/edges + `accents[5]`),
  stored in a `thread_local Cell<Palette>` (`pal()`, `apply_theme(&settings)`).
  All former `const BG/SURFACE/.../ACCENTS` identifiers and the inline hex literals
  were replaced with `pal().field` accessors (mechanical pass; no compile-time
  palette constants remain). `accent_for(idx)` reads `pal().accents`.
  Dark palette = previous colours; light palette = 0xf3f5f8 bg, white surfaces,
  0x141821 text, deeper accent shades (amber 0xb86a12, teal 0x0f8a80, blue 0x3f5ee8,
  violet 0x9244c7, green 0x1c8f4d) with white on-accent text; accent tints/borders
  are `rgb_mix` with the surface colour; dark accent tints mix with 0x0b0d14.
  Buttons keep a `solid_edge` border; tmp tinted buttons use `btn_tint_*` (dark:
  white overlays, light: black overlays); overlay backdrop is 0x04060ae6 dark /
  0x10141f80 light; logo bars use `logo_fg` (dark 0x1a1206, light white).
- Follow system: `system_prefers_dark()` runs `gsettings get
  org.gnome.desktop.interface color-scheme` (prefer-dark -> dark, prefer-light/default
  -> light), then `gdbus ... org.freedesktop.portal.Settings.Read
  org.freedesktop.appearance color-scheme` (uint32 1 dark, 2 light), default dark.
  On this machine gsettings says prefer-dark. Re-evaluated in `CacheApp::new` and
  `open_settings`.
- Settings → Appearance section (first): theme segmented control
  Follow system / Light / Dark and 5 accent swatches (selected shows a tick, outline
  in TEXT); current system preference and accent name shown in the row captions.
- Verified in headless sway with a temporary preview hook build (light dashboard
  amber, light settings + blue accent, dark teal dashboard, light disks + green
  accent, and Follow system forced light via a fake `gsettings` earlier in PATH);
  clean build installed and relaunched (0 preview references). Screenshots:
  theme_light.png, theme_dark_teal.png, settings_light.png, settings.png refreshed.

## Compact sidebar

`sidebar_collapsed: bool` on `CacheApp` (default false). Toggle: icon button in the
brand row (expanded, panel-left-close icon, tooltip "Hide sidebar (Ctrl+B)") or the
amber-tinted panel-left-open button at the top of the 64 px rail (tooltip "Show
sidebar (Ctrl+B)"); also the `ToggleSidebar` action bound to `ctrl-b` (registered next
to Refresh inside the window-creation closure because that is where `weak` lives).
`sidebar_width(compact)` = 228 / 64 and `render()` subtracts it from `viewport_size`
for `content_w`, so the dashboard/pages reflow when the sidebar collapses. Compact
mode: `sidebar_item(..., compact, ...)` hides the text label, centers the 18 px icon
in a 36 px row, adds a `SidebarTip` tooltip (tiny Render view: SURFACE_2 rounded 8 px
chip); `sidebar_group(label, compact, items)` draws a 1 px divider instead of the
uppercase label (first group passes an empty label so no divider above it); brand row
is replaced by the toggle button; live status shows only the dot. Screenshots
`dashboard.png` (expanded with toggle) and `sidebar_compact.png` (collapsed rail)
captured from the clean/hooked builds in headless sway; preview hook removed before
the final build (0 preview references).

## Responsive content

`render()` reads `window.viewport_size().width` and derives
`content_w = width - 228 (sidebar) - 48 (scroll padding)`; it passes that to
`render_overview(content_w)` and `render_cards(content_w, cx)`:
- overview tiles: one flex row when `content_w >= 860`, else two rows of two.
- volume cards: flex row for 1-2 cards when `content_w >= 880`, 2-column grid for 3+
  cards when wide, otherwise a 1-column grid (cards keep their `flex_1` for the row
  layout; grid items ignore it and fill the column).
- Disks (`max_w(980)`), Settings (`max_w(780)`) and guide pages (`max_w(820)`) lost
  their fixed max widths and now fill the content width.
Verified in a headless sway (`WLR_BACKENDS=headless`, output resized via swaymsg) so
the user's Hyprland workspace was not touched: 1080x700 (2x2 tiles, stacked cards,
full-width pages), 1220x850 (same as before: 4 tiles + 2 cards), 1600x950 and
1900x1050 (everything stretches). The bottom width limit is the window's 1080 px
minimum. Screenshots at 1220x850 refreshed from that run.

## Final layout verification

Clean build (0 hook/preview/Page::Setup references) installed and launched:
dashboard opens with sidebar CACHE (Dashboard, Disks), SUPPORT (Guide, Help center),
SYSTEM (Settings) - no Add disk / Benchmark / First setup item - header "Dashboard" with
amber Add disk beside Refresh. Disks/Guide/Help/Settings pages and the fake-disk
wizard-step captures came from a temporary preview hook build without the First setup
sidebar item; after the wizard was returned to a first-run popup (`overlay(dialog)` in
`render_setup_wizard`, `maybe_auto_wizard` sets `wizard = Some(fresh_wizard())` only,
`Page::Setup` removed, `open_wizard` removed) the clean build was reinstalled and
relaunched. Screenshots refreshed: dashboard.png, disks.png, guide_setup.png,
guide_recovery.png (Help center), settings.png. Wizard screenshots in `screenshots/`
are older captures (wizard popup layout itself is unchanged from the earlier build,
only the page behind it is now this sidebar build).

## First setup wizard

Wizard popup (no sidebar entry); opens automatically on first run when
`status.volumes` is empty. Minimal card (560 px): brand row + "Step N of 4", thin
4-segment progress bar, one heading, one description, quiet text buttons left
(Close / Back / Rescan), one amber primary right (Get started ->, Continue ->,
Erase SSD & finish, Done). Steps: Welcome (only "Welcome" + a description of what the
app does, no lists) -> cache drive (2-column grid of option cards from helper
`setup-candidates`: whole SSD/NVMe drives; states ready / in_use / system / has_data;
only `ready` selectable) -> disks to accelerate (2-column selectable cards from
uncached partitions + "Cache space per disk" allocation editor) -> review (compact
summary with the chosen per-disk sizes + amber warning) -> `setup <cache_dev>
<targets_csv> <sizes_mib_csv>` -> success card.

### Capacity split (SSD -> HDDs)

- Helper `setup(cache_arg, targets_arg, sizes_arg)`: usable = total sectors minus the
  GPT head (2048 sectors) and tail (~34 sectors); `pool_sectors = usable - n * 262144`
  (128 MiB metadata per target, always taken off the top). `sizes_arg` is a comma list
  of MiB per target in target order; empty -> each target gets
  `(pool_sectors / n / 2048) * 2048` sectors. Validation: sizes count == targets,
  each >= 1024 MiB (MIN_DATA 2 097 152 sectors), sum <= pool (else error
  "Requested cache space ... exceeds ..."); unused remainder stays free for
  `add-disk`. Partitions are laid out sequentially: meta (128 MiB) + data (chosen
  size) per target, so later unallocated sectors are available for future slices.
- GUI wizard: `sizes_mib: Vec<u64>` parallel to `targets`; on selecting cache/targets
  or rescan it resets to `wizard_even_mib(pool, n)` = `(pool/n/256)*256` MiB when
  >= 1024 MiB each. `wizard_pool_mib(c, cd, n)` mirrors the helper formula. The
  Targets step lists each selected disk with `-` / size / `+` in 512 MiB steps
  (`wizard_adjust_size`), min 1024 MiB, capped at `pool - 1024*(n-1)`; raising a disk
  shrinks the other disks (largest first, never below 1 GiB) so `+` works straight
  from the even split; lowering leaves the space unallocated. "Even split" resets.
  `Continue` and `Erase SSD & finish` are disabled unless the sizes are valid
  (`targets_ready`). The wizard always sends explicit sizes (helper's empty=even path
  stays as a CLI fallback).
- Worked example: 13.41 GiB Optane M10 (2 targets) -> 2 x 128 MiB metadata + about
  6.58 GiB cache data each; fake 1 TB SSD (2 targets) -> 465.50 GiB each, 0.26 GiB
  left free.

Helper `setup-candidates` returns `{cache_disks[], targets[]}`; `setup` validates
everything, unmounts targets, wipes only the cache disk (`sfdisk --wipe always`),
zeroes metadata, writes units/fstab/registry, enables/starts/mounts each volume and
rolls everything back on any failure. On this machine only `/dev/nvme1n1` (in use:
podaci, frossbit) and `/dev/nvme0n1` (system) are SSDs/NVMe and there are no uncached
partitions, so the wizard honestly shows the in-use / system cards, "No unused SSD or
NVMe right now" and a disabled Continue. `setup` error paths verified; success path
untested on real hardware. Wizard screenshots 3-5 (and the adjusted-split one) used a
temporary preview hook with a fake Samsung 870 + two 4 TB HDDs; removed before the
final build (0 preview references in source).
