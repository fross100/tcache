# TCache

TCache is a desktop app for Linux that lets you use a spare SSD or NVMe drive as a
write-back cache for slower hard disks. It sets up and controls the Linux `dm-cache`
block cache and gives you a clean dashboard to see how the cache is performing,
manage disks, and keep an eye on drive health.

Built with **Rust** and **GPUI 0.3** (GPU-rendered UI, Wayland backend).

![dashboard](screenshots/dashboard.png)

More screens: [compact sidebar](screenshots/sidebar_compact.png),
[activity](screenshots/activity.png), [health checks](screenshots/health.png),
[disks](screenshots/disks.png), [light theme](screenshots/theme_light.png),
[dark theme, teal accent](screenshots/theme_dark_teal.png),
[light settings](screenshots/settings_light.png),
[container blocker](screenshots/activate_blocked.png),
[stop confirmation](screenshots/stop_confirm.png),
[SMART alert](screenshots/smart_alert.png),
[remove confirmation](screenshots/remove_confirm.png),
[write-through](screenshots/write-through.png),
[pending writes](screenshots/write-back-dirty.png),
[benchmark setup](screenshots/benchmark_setup.png),
[benchmark running](screenshots/bench_running.png),
[benchmark results](screenshots/bench_done.png),
[cache deactivated](screenshots/deactivated.png),
[deactivate confirmation](screenshots/deactivate_confirm.png),
[add disk](screenshots/add_disk.png),
[first setup: welcome](screenshots/wizard_welcome.png),
[first setup: cache drive](screenshots/wizard_cache_disk.png),
[first setup: disks](screenshots/wizard_targets.png),
[first setup: split](screenshots/wizard_targets_split.png),
[first setup: review](screenshots/wizard_review.png),
[first setup: done](screenshots/wizard_done.png),
[guide: first setup](screenshots/guide_setup.png),
[guide: activate & deactivate](screenshots/guide_control.png),
[guide: recovery & tips](screenshots/guide_recovery.png).

## What it does

- Uses a spare SSD or NVMe drive as a cache in front of slower hard disks through the
  kernel's `dm-cache` target. Filesystems are never reformatted and your files stay on
  the hard disks.
- **First setup wizard**: pick an empty SSD/NVMe drive, choose the hard disks to
  accelerate, adjust how the cache space is divided between them, review, and apply.
- **Dashboard**: read hit rate with a short history sparkline, cache usage, pending
  writes, drive temperature/life/SMART state, and one card per cached volume with
  live read/write counters, cache mode, cache slice usage and benchmark controls.
- **Cache modes**: switch between *write-back* (faster) and *write-through* (safer if
  the cache drive fails) at runtime. The choice is saved for the next boot.
- **Flush to disk**: write pending blocks to the hard disk on demand, with live
  progress.
- **Activate / Deactivate**: turn the cache for a volume off (mounting the hard disk
  directly) and back on again without touching the filesystem or removing the cache
  slices.
- **Add disk / Remove disk**: attach another data partition to the cache using free
  cache space, or detach a deactivated volume and free its cache slices. Removing
  never touches files on the hard disk.
- **Blocked by open programs?** When containers hold files under a mount, TCache can
  stop the Docker/Podman containers (after confirmation) and retry; other programs
  are detected, named, and left alone.
- **Disks page**: every physical drive and partition with role, filesystem free
  space, usage bar and SMART health, plus how much cache space is still free.
- **Health page**: a list of checks covering the helper, permissions, cache drive,
  SMART state, cache slices, boot units (including their device dependencies),
  fstab entries and mount state. Can start each ATA drive's own long self-test,
  copy a diagnostics bundle, and alerts when SMART counters get worse.
- **Benchmark**: three quick passes (sequential read, random 4 KiB read, sequential
  write) through the cached volume, with a history of past runs and deltas.
- **Activity**: a session log of every action with its result.
- **Guide pages**: plain-language explanations of how the cache works, activation,
  recovery and tips.
- **Themes and accent colour**: dark, light, follow the desktop preference live, and
  pick an accent colour used across the interface.
- **Ergonomics**: compact icon-only sidebar, responsive layout, remembered window
  size and last page, full keyboard navigation (`Tab` / `Shift+Tab`, `Enter`/`Space`,
  `Esc`) and customizable shortcuts.

## How it works

TCache splits the cache drive into a small metadata partition and a data partition
for each cached hard disk, then builds one `dm-cache` device per volume. Small
systemd units create those devices before local filesystems are mounted, and the
volumes are mounted through their cache devices. A udev rule hides the raw
partitions from desktop automounters.

Switching a volume off writes pending data back to the hard disk, mounts the hard
disk directly and disables the boot unit; switching it back on reuses the existing
metadata so the cache starts warm. Removing a volume frees its cache partitions and
leaves the hard disk as a normal disk.

The GUI runs as your normal user. A small root helper performs the privileged
operations (reading cache statistics, creating/removing devices, updating boot
configuration) through a narrowly scoped passwordless sudo rule.

## Requirements

- Linux with systemd, util-linux, e2fsprogs, kmod, smartmontools.
- Docker and/or Podman installed only if you want the "stop containers" helper to
  find containers (the app works without them).
- To build: a Rust toolchain (edition 2024) and the GPUI system dependencies for
  your distribution.
- Optional, for the VM end-to-end test: `qemu-base`, `mtools`, `dosfstools`,
  `/dev/kvm` and internet access to download a cloud image.

## Install

```sh
./install.sh
```

The script builds the release binaries and installs:

- the GUI in `~/.local/bin`
- the root helper (with sudo)
- a desktop entry and an icon

You can override the install locations with `BIN_DIR`, `HELPER_PATH`, `APP_DIR`,
`ICON_DIR`, `SUDO`, `CARGO_TARGET_DIR` or skip the helper with `SKIP_HELPER=1`.

### Uninstall

```sh
./install.sh --uninstall
```

This removes the GUI, desktop entry, icon and helper. Settings, the volume registry,
cache units, fstab entries and the udev/sudoers files are kept so existing cached
volumes keep working; deactivate volumes first if you want to remove the cache
configuration as well.

## Using TCache

- **First run**: when no volumes are configured, the setup wizard opens by itself.
  It is also useful to test the flow on a virtual machine before touching real
  disks.
- **Everyday use**: the sidebar switches between *Dashboard*, *Disks*, *Activity*,
  *Health*, *Settings* and the support pages; *Add disk* and *Refresh* live in the
  Dashboard header.
- **Settings**: theme, accent colour, refresh interval, benchmark default,
  confirmation prompts and remappable keyboard shortcuts; changes save
  automatically.

## Safety notes

- Write-back mode keeps recent writes on the cache drive for a short time. If the
  cache drive fails before those writes reach the hard disk, that recent data can
  be lost. Write-through mode avoids this at the cost of slower writes.
- Deactivating or flushing saves pending writes first.
- Removing a disk from the cache never erases data on that disk, only the cache
  space reserved for it.
- Back up important data before changing storage configuration, and watch the
  Health page for SMART warnings or failing self-tests.

## Development

```sh
cargo build --release --bins
cargo test --bins
```

- `src/model.rs`: shared data structures exchanged between the GUI and the helper.
- `src/bench.rs`: direct-I/O benchmark file helpers.
- `src/bin/helper.rs`: root helper (status, disk listing, checks, setup, add/remove
  disk, activate/deactivate, mode switching, SMART tests).
- `src/bin/gui.rs`: GPUI desktop application.
- `install.sh`, `packaging/`: installer, desktop entry and icon.

### Tests

- `cargo test --bins` runs the helper and GUI unit tests (size allocation rules,
  parsing of kernel status lines, unit dependency parsing, desktop preference
  parsing, palette checks, benchmark records, SMART trend diffs, shortcut and
  container-hint helpers).
- `./vm-test.sh` boots a throwaway cloud VM with a spare virtual NVMe drive and a
  virtual hard disk and exercises the real helper end to end: first setup, write and
  read through the cache, deactivate, activate, reboot and automatic cache restore,
  then remove-disk. Everything happens inside the VM; host disks and configuration
  are never touched.
