# TCache development notes

TCache is a Rust + GPUI desktop app that manages a Linux `dm-cache` block cache
in front of slower hard disks. The project crate and binaries are `tcache` (GUI
plus `--version` / `--bench`) and `tcache-helper` (root helper).

## Layout

- `src/model.rs` — JSON structures shared between GUI and helper.
- `src/bench.rs` — direct-I/O benchmark file helpers.
- `src/bin/helper.rs` — privileged helper: status, disks, checks, setup,
  add/remove disk, activate/deactivate, mount/unmount, mode switching, SMART tests.
- `src/bin/gui.rs` — GPUI application (dashboard, disks, activity, health,
  settings, guides, first-run wizard).
- `install.sh`, `packaging/` — installer, desktop entry and icon.
- `vm-test.sh` — throwaway QEMU end-to-end test of the real helper.

## Cache setup

- One `dm-cache` device per cached volume, with a metadata partition and a cache
  data partition on the cache drive. The original filesystem stays on the hard
  disk; no reformatting or data conversion.
- A systemd oneshot unit assembles each dm-cache device before local filesystems
  are mounted. `/etc/fstab` mounts the volume through `/dev/mapper/<volume>-cache`
  with `x-systemd.requires` pointing at that unit.
- A udev rule hides the raw cache partitions and cached origin partitions from
  desktop automounters.
- The helper keeps its registry in `/var/lib/tcache/volumes.json`; the GUI keeps
  settings in `~/.config/tcache/settings.json`.
- Legacy config/registry paths, partition label prefixes, helper path and JSON
  field names are still read for existing installs.

## Behavior notes

- Write-back mode keeps recent writes on the cache drive briefly; write-through
  writes to both devices. Switching modes or flushing makes the cache start
  learning the hot set again.
- Deactivate flushes dirty blocks, unmounts the cached filesystem, removes the dm
  device, points fstab at the raw partition and disables the boot unit while
  keeping the cache slices so Activate can start warm.
- Mount/unmount from the Disks page only mounts or unmounts the configured mount
  point. Unmount flushes dirty blocks first; mounting brings the volume back
  without changing its boot configuration.
- If Docker or Podman containers hold files under a mount, the helper can stop
  those containers after confirmation and retry. Other processes are detected
  and named only.
- The GUI runs unprivileged and calls the helper through a narrow passwordless
  sudoers entry. The helper validates inputs and invokes external tools with
  argument vectors, never a shell.

## Verification

- `cargo test` covers model compatibility, size allocation, status/unit parsing,
  desktop preference parsing, palette checks, benchmark records, SMART trend
  diffs, shortcut helpers and container hints.
- `./vm-test.sh` boots a throwaway cloud VM with a spare virtual NVMe drive and a
  virtual hard disk and exercises setup, write/read through the cache,
  deactivate/activate, reboot restore, unmount/mount and remove-disk. Host disks
  and configuration are never touched.
