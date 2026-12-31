//! Root-side helper for the TCache GUI.
//!
//! Installed as /usr/local/libexec/tcache-helper with a NOPASSWD sudoers entry for
//! the desktop user, so the GUI can read dm-cache statistics and switch cache modes
//! without a password prompt. Input is validated strictly; every external command is
//! invoked with an argument vector (never through a shell).
//!
//!   tcache-helper status
//!   tcache-helper set-mode <volume> <writeback|writethrough>
//!   tcache-helper flush <volume>
//!   tcache-helper deactivate <volume>
//!   tcache-helper activate <volume>
//!   tcache-helper mount-volume <volume>
//!   tcache-helper unmount-volume <volume>
//!   tcache-helper stop-blockers-activate <volume>
//!   tcache-helper stop-blockers-deactivate <volume>
//!   tcache-helper stop-blockers-unmount <volume>
//!   tcache-helper candidates
//!   tcache-helper disks
//!   tcache-helper add-disk <block-device>
//!   tcache-helper setup-candidates
//!   tcache-helper setup <cache-disk> <target1,target2,...> [<mib1,mib2,...>]
//!   tcache-helper remove-disk <volume>
//!   tcache-helper check
//!   tcache-helper smart-test <disk>

use tcache::model::{ActionResult, CacheDiskItem, CheckItem, CheckReport, DiskChoices, DiskInfo, DiskItem, DiskReport, CacheInfo, PartInfo, SetupCandidates, Status, VolumeStatus};
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DMSETUP: &str = "/usr/bin/dmsetup";
const SMARTCTL: &str = "/usr/bin/smartctl";
const SYSTEMCTL: &str = "/usr/bin/systemctl";
const SFDISK: &str = "/usr/bin/sfdisk";
const BLKID: &str = "/usr/bin/blkid";
const LSBLK: &str = "/usr/bin/lsblk";
const TUNE2FS: &str = "/usr/bin/tune2fs";

const UNIT_DIR: &str = "/etc/systemd/system";
const STATE_DIR: &str = "/var/lib/tcache";
const VOLUMES_FILE: &str = "/var/lib/tcache/volumes.json";
const LEGACY_VOLUMES_FILE: &str = "/var/lib/optane-cache/volumes.json";
const HELPER_PATH: &str = "/usr/local/libexec/tcache-helper";
const SUDOERS_FILE: &str = "/etc/sudoers.d/90-tcache";
const UDEV_RULE: &str = "/etc/udev/rules.d/90-tcache-ignore.rules";
const LEGACY_UDEV_RULE: &str = "/etc/udev/rules.d/90-optane-cache-ignore.rules";
const SETUP_META: u64 = 262_144; // 128 MiB cache metadata per volume
const SETUP_MIN_DATA: u64 = 2_097_152; // 1 GiB cache data per volume

/// One cached volume. Persisted in /var/lib/tcache/volumes.json so disks added
/// from the GUI survive restarts. Earlier installs stored it under /var/lib/optane-cache.
/// Fields are leaked &'static str because the helper is a short-lived CLI process.
#[derive(Clone, Serialize)]
struct VolSpec {
    id: &'static str,
    dm_name: &'static str,
    mount: &'static str,
    origin_partuuid: &'static str,
    data_partuuid: &'static str,
    service: &'static str,
    fs_type: &'static str,
}

#[derive(Deserialize)]
struct VolSpecRaw {
    id: String,
    dm_name: String,
    mount: String,
    origin_partuuid: String,
    data_partuuid: String,
    service: String,
    #[serde(default)]
    fs_type: Option<String>,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn save_volumes(vols: &[VolSpec]) -> Result<(), String> {
    fs::create_dir_all(STATE_DIR).map_err(|e| format!("cannot create {STATE_DIR}: {e}"))?;
    let tmp = format!("{VOLUMES_FILE}.tmp");
    let json = serde_json::to_string_pretty(vols).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(|e| format!("cannot write {tmp}: {e}"))?;
    fs::rename(&tmp, VOLUMES_FILE).map_err(|e| format!("cannot replace {VOLUMES_FILE}: {e}"))
}

fn parse_volumes(text: &str) -> Vec<VolSpec> {
    serde_json::from_str::<Vec<VolSpecRaw>>(text)
        .map(|raw| {
            raw.into_iter()
                .map(|r| VolSpec {
                    id: leak(r.id),
                    dm_name: leak(r.dm_name),
                    mount: leak(r.mount),
                    origin_partuuid: leak(r.origin_partuuid),
                    data_partuuid: leak(r.data_partuuid),
                    service: leak(r.service),
                    fs_type: leak(r.fs_type.unwrap_or_else(|| "ext4".into())),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn load_volumes() -> Vec<VolSpec> {
    if let Ok(text) = fs::read_to_string(VOLUMES_FILE) {
        return parse_volumes(&text);
    }
    if let Ok(text) = fs::read_to_string(LEGACY_VOLUMES_FILE) {
        let vols = parse_volumes(&text);
        if !vols.is_empty() {
            let _ = save_volumes(&vols);
        }
        return vols;
    }
    Vec::new()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str);
    let out = match arg(0) {
        Some("status") => serde_json::to_string(&collect_status()).unwrap_or_default(),
        Some("set-mode") => serde_json::to_string(&set_mode(arg(1).unwrap_or(""), arg(2).unwrap_or(""))).unwrap_or_default(),
        Some("flush") => serde_json::to_string(&flush(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("deactivate") => serde_json::to_string(&deactivate(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("activate") => serde_json::to_string(&activate(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("mount-volume") => serde_json::to_string(&mount_volume(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("unmount-volume") => serde_json::to_string(&unmount_volume(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("stop-blockers-activate") => serde_json::to_string(&stop_blockers_activate(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("stop-blockers-deactivate") => serde_json::to_string(&stop_blockers_deactivate(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("stop-blockers-unmount") => serde_json::to_string(&stop_blockers_unmount(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("candidates") => serde_json::to_string(&collect_choices()).unwrap_or_default(),
        Some("disks") => serde_json::to_string(&collect_disks()).unwrap_or_default(),
        Some("add-disk") => serde_json::to_string(&add_disk(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("setup-candidates") => serde_json::to_string(&collect_setup_candidates()).unwrap_or_default(),
        Some("setup") => serde_json::to_string(&setup(arg(1).unwrap_or(""), arg(2).unwrap_or(""), arg(3).unwrap_or(""))).unwrap_or_default(),
        Some("remove-disk") => serde_json::to_string(&remove_disk(arg(1).unwrap_or(""))).unwrap_or_default(),
        Some("check") => serde_json::to_string(&collect_check()).unwrap_or_default(),
        Some("smart-test") => serde_json::to_string(&smart_test(arg(1).unwrap_or(""))).unwrap_or_default(),
        _ => {
            eprintln!("usage: tcache-helper status | set-mode <volume> <writeback|writethrough> | flush <volume> | deactivate <volume> | activate <volume> | mount-volume <volume> | unmount-volume <volume> | candidates | disks | add-disk <device> | setup-candidates | setup <cache-disk> <targets> [sizes_mib] | remove-disk <volume> | check | smart-test <disk> | stop-blockers-activate <volume> | stop-blockers-deactivate <volume> | stop-blockers-unmount <volume>");
            std::process::exit(2);
        }
    };
    println!("{out}");
}

// ---------------------------------------------------------------- commands

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(cmd).args(args).output().map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if err.is_empty() { format!("{cmd} exited with {}", output.status) } else { err })
    }
}

fn first_line(s: &str) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    line.strip_prefix("device-mapper: ").unwrap_or(line).to_string()
}

/// Suspend the device, load `table` as the inactive table, then resume it.
fn switch_table(dm_name: &str, table: &str) -> Result<(), String> {
    run(DMSETUP, &["suspend", dm_name]).map_err(|e| format!("suspend failed: {}", first_line(&e)))?;
    match run(DMSETUP, &["reload", dm_name, "--table", table]) {
        Ok(_) => match run(DMSETUP, &["resume", dm_name]) {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = run(DMSETUP, &["resume", dm_name]);
                Err(format!("resume failed: {}", first_line(&e)))
            }
        },
        Err(e) => {
            let _ = run(DMSETUP, &["resume", dm_name]);
            Err(format!("reload failed: {}", first_line(&e)))
        }
    }
}

fn mode_label(mode: &str) -> &str {
    match mode {
        "writeback" => "write-back",
        "writethrough" => "write-through",
        "passthrough" => "passthrough",
        other => other,
    }
}

fn set_mode(id: &str, mode: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    if !matches!(mode, "writeback" | "writethrough") {
        return fail(format!("unsupported cache mode '{mode}'"));
    }
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    let table = match run(DMSETUP, &["table", spec.dm_name]) {
        Ok(t) => t,
        Err(e) => return fail(format!("{} is not assembled right now: {}", spec.id, first_line(&e))),
    };
    let (new_table, current) = match replace_mode(&table, mode) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    if current != mode {
        if let Err(e) = switch_table(spec.dm_name, &new_table) {
            return fail(format!("could not switch {} live: {e}", spec.id));
        }
    }
    if let Err(e) = persist_mode(spec, mode) {
        return fail(format!("switched live, but updating {} failed: {e}", spec.service));
    }
    ActionResult {
        ok: true,
        message: if current == mode {
            format!("{} is already in {} mode", spec.id, mode_label(mode))
        } else {
            format!("{} switched to {} mode", spec.id, mode_label(mode))
        },
    }
}

/// Run dm-cache's "cleaner" policy until every dirty block has been written back to the
/// HDD, then restore the original table (smq). Used by `flush` and before `deactivate`.
struct CleanOutcome {
    clean: bool,
    last_dirty_bytes: u64,
    elapsed: Duration,
    restore_error: Option<String>,
}

fn run_cleaner(spec: &VolSpec) -> Result<CleanOutcome, String> {
    let table = run(DMSETUP, &["table", spec.dm_name])?;
    let tokens: Vec<&str> = table.split_whitespace().collect();
    let Some(policy_pos) = tokens.iter().position(|t| *t == "smq" || *t == "cleaner") else {
        return Err(format!("unexpected dm table: {table}"));
    };
    if tokens[policy_pos] == "cleaner" {
        return Err("a flush is already running for this volume".into());
    }
    let mut cleaner = tokens.clone();
    cleaner[policy_pos] = "cleaner";
    let cleaner_table = cleaner.join(" ");

    let started = Instant::now();
    switch_table(spec.dm_name, &cleaner_table).map_err(|e| format!("could not start the cleaner policy: {e}"))?;

    let mut last_dirty: Option<u64> = None;
    let mut clean = false;
    while started.elapsed() < Duration::from_secs(300) {
        std::thread::sleep(Duration::from_millis(250));
        let parsed = run(DMSETUP, &["status", spec.dm_name])
            .ok()
            .and_then(|o| parse_dm_status(o.lines().next().unwrap_or("")));
        if let Some(p) = parsed {
            last_dirty = Some(p.dirty * p.block_size_sectors * 512);
            if p.dirty == 0 {
                clean = true;
                break;
            }
        }
    }

    let restore_error = switch_table(spec.dm_name, &table).err();
    Ok(CleanOutcome { clean, last_dirty_bytes: last_dirty.unwrap_or(0), elapsed: started.elapsed(), restore_error })
}

/// Flush every dirty block back to the HDD (policy "cleaner"), wait for the dirty
/// counter to reach zero, then restore the original table with "smq".
fn flush(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if let Err(e) = run(DMSETUP, &["table", spec.dm_name]) {
        return fail(format!("{} is not assembled right now: {}", spec.id, first_line(&e)));
    }
    let outcome = match run_cleaner(spec) {
        Ok(o) => o,
        Err(e) => return fail(e),
    };
    let secs = outcome.elapsed.as_secs_f32();
    if let Some(e) = outcome.restore_error {
        return fail(format!("flush finished with a problem: could not restore the smq policy: {e}"));
    }
    if !outcome.clean {
        return fail(format!("still {} dirty after {:.0} s; smq policy restored, try flushing again", fmt_mib(outcome.last_dirty_bytes), secs));
    }
    ActionResult {
        ok: true,
        message: format!("{}: all dirty data is on the HDD ({:.1} s). Cache policy hints were reset, so the hot set will rebuild.", spec.id, secs),
    }
}

fn unit_name(spec: &VolSpec) -> String {
    format!("mnt-{}.mount", spec.id)
}

fn service_enabled(spec: &VolSpec) -> bool {
    run(SYSTEMCTL, &["is-enabled", spec.service]).map(|s| s.trim() == "enabled").unwrap_or(false)
}

/// Upsert the fstab line for this volume's mount point: either the dm-cache device
/// (`cached = true`) or the raw partition by PARTUUID (`cached = false`).
fn fstab_set_mount(spec: &VolSpec, cached: bool) -> Result<(), String> {
    let path = "/etc/fstab";
    let content = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let fs_type = spec.fs_type;
    let new_line = if cached {
        format!(
            "/dev/mapper/{}  {}  {}  defaults,nofail,x-systemd.device-timeout=10,x-systemd.requires={},x-gvfs-show,x-gvfs-name={},x-gvfs-icon=drive-harddisk  0 2",
            spec.dm_name, spec.mount, fs_type, spec.service, spec.id
        )
    } else {
        format!(
            "PARTUUID={}  {}  {}  defaults,nofail,x-systemd.device-timeout=10,x-gvfs-show,x-gvfs-name={},x-gvfs-icon=drive-harddisk  0 2",
            spec.origin_partuuid, spec.mount, fs_type, spec.id
        )
    };
    let mut out = String::with_capacity(content.len() + 200);
    let mut replaced = false;
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let is_mount = !line.trim_start().starts_with('#') && fields.get(1) == Some(&spec.mount);
        if is_mount {
            out.push_str(&new_line);
            replaced = true;
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    if !replaced {
        // new volume added from the GUI: append a fresh entry
        out.push_str(&new_line);
        out.push('\n');
    }
    let backup = "/etc/fstab.tcache.orig";
    if !Path::new(backup).exists() {
        let _ = fs::write(backup, &content);
    }
    fs::write(path, out).map_err(|e| format!("cannot write {path}: {e}"))
}

/// Remove the fstab entry for `mount` (used when rolling back a failed add-disk).
fn fstab_remove_mount(mount: &str) -> Result<(), String> {
    let path = "/etc/fstab";
    let content = fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let mut out = String::with_capacity(content.len());
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let is_mount = !line.trim_start().starts_with('#') && fields.get(1) == Some(&mount);
        if !is_mount {
            out.push_str(line);
            out.push('\n');
        }
    }
    fs::write(path, out).map_err(|e| format!("cannot write {path}: {e}"))
}

/// Turn caching off for a volume: flush dirty blocks, unmount the cached filesystem,
/// remove the dm device, point /mnt/<vol> at the raw HDD partition and disable the
/// boot unit. Everything on the cache drive (metadata + cached blocks) is left intact, so
/// `activate` brings the cache back warm.
fn deactivate(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if run(DMSETUP, &["info", spec.dm_name]).is_err() {
        return fail(format!("{} has no active cache right now, so there is nothing to deactivate.", spec.id));
    }

    // 1) flush every dirty block to the HDD
    let outcome = match run_cleaner(spec) {
        Ok(o) => o,
        Err(e) => return fail(format!("could not flush dirty blocks before deactivation: {e}")),
    };
    if let Some(e) = outcome.restore_error {
        return fail(format!("flush failed, cache left active: {e}"));
    }
    if !outcome.clean {
        return fail(format!(
            "still {} dirty after {:.0} s; cache left active \u{2014} try again",
            fmt_mib(outcome.last_dirty_bytes),
            outcome.elapsed.as_secs_f32()
        ));
    }

    // 2) unmount the cached filesystem
    if mount_info(spec.mount).is_some() {
        let _ = run(SYSTEMCTL, &["stop", &unit_name(spec)]);
        if mount_info(spec.mount).is_some() {
            let _ = run("/usr/bin/umount", &[spec.mount]);
        }
        if mount_info(spec.mount).is_some() {
            return fail(format!(
                "could not unmount {} \u{2014} something is still using it. Close it and try again; the cache is still active and clean.{}",
                spec.mount,
                mount_busy_detail(&spec.mount)
            ));
        }
    }

    // 3) remove the dm device
    if let Err(e) = run(DMSETUP, &["remove", spec.dm_name]) {
        let _ = run(SYSTEMCTL, &["start", &unit_name(spec)]);
        return fail(format!(
            "could not remove {}: {} \u{2014} the disk was re-mounted through the cache",
            spec.dm_name,
            first_line(&e)
        ));
    }

    // 4) fstab -> raw partition, disable the boot unit, mount the raw disk
    if let Err(e) = fstab_set_mount(spec, false) {
        let _ = fstab_set_mount(spec, true);
        let _ = run(SYSTEMCTL, &["daemon-reload"]);
        let _ = run(SYSTEMCTL, &["start", spec.service]);
        let _ = run(SYSTEMCTL, &["start", &unit_name(spec)]);
        return fail(format!("could not update /etc/fstab: {e}; the cache was re-enabled"));
    }
    let _ = run(SYSTEMCTL, &["disable", spec.service]);
    let _ = run(SYSTEMCTL, &["daemon-reload"]);

    if run(SYSTEMCTL, &["start", &unit_name(spec)]).is_err() {
        let _ = run("/usr/bin/mount", &[spec.mount]);
    }
    let raw_dev = format!("/dev/{}", part_dev(spec.origin_partuuid));
    match mount_info(spec.mount) {
        Some((src, _)) if src != format!("/dev/mapper/{}", spec.dm_name) => ActionResult {
            ok: true,
            message: format!(
                "{}: cache deactivated \u{2014} dirty data is on the HDD, {} is mounted directly from {}, and {} is disabled for boot. The cache slice is kept, so Activate cache brings it back warm.",
                spec.id, spec.mount, raw_dev, spec.service
            ),
        },
        other => fail(format!(
            "cache device removed and fstab updated, but {} is not mounted from the raw disk ({}). Mount it with: sudo mount {}",
            spec.mount,
            other.map(|(s, _)| s).unwrap_or_else(|| "nothing".into()),
            spec.mount
        )),
    }
}

/// Turn caching back on for a volume that was deactivated: unmount the raw mount,
/// point fstab back at /dev/mapper/<vol>-cache, re-enable the boot unit, build the dm
/// device (existing metadata/cached blocks on the cache drive are reused) and mount it.
fn activate(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    let dm_live = run(DMSETUP, &["info", spec.dm_name]).is_ok();
    let through_cache = mount_info(spec.mount).map(|(s, _)| s == format!("/dev/mapper/{}", spec.dm_name)).unwrap_or(false);
    if dm_live && through_cache {
        return ActionResult { ok: true, message: format!("{} is already cached and active.", spec.id) };
    }

    // 1) unmount whatever is mounted there now
    if mount_info(spec.mount).is_some() {
        let _ = run(SYSTEMCTL, &["stop", &unit_name(spec)]);
        if mount_info(spec.mount).is_some() {
            let _ = run("/usr/bin/umount", &[spec.mount]);
        }
        if mount_info(spec.mount).is_some() {
            return fail(format!(
                "could not unmount {} to switch it to the cache \u{2014} something is still using it. Close it and try again.{}",
                spec.mount,
                mount_busy_detail(&spec.mount)
            ));
        }
    }

    // 2) fstab -> cached device, enable the boot unit
    if let Err(e) = fstab_set_mount(spec, true) {
        let _ = run(SYSTEMCTL, &["start", &unit_name(spec)]);
        return fail(format!("could not update /etc/fstab: {e}"));
    }
    let _ = run(SYSTEMCTL, &["enable", spec.service]);
    let _ = run(SYSTEMCTL, &["daemon-reload"]);

    // 3) build the dm device if it is not there (reuses the cache state on the cache drive)
    if !dm_live {
        let active = run(SYSTEMCTL, &["is-active", spec.service]).map(|s| s.trim() == "active").unwrap_or(false);
        let action = if active { "restart" } else { "start" };
        if let Err(e) = run(SYSTEMCTL, &[action, spec.service]) {
            let _ = fstab_set_mount(spec, false);
            let _ = run(SYSTEMCTL, &["disable", spec.service]);
            let _ = run(SYSTEMCTL, &["daemon-reload"]);
            let _ = run(SYSTEMCTL, &["start", &unit_name(spec)]);
            return fail(format!(
                "could not create {}: {} \u{2014} the disk was re-mounted without the cache",
                spec.dm_name,
                first_line(&e)
            ));
        }
    }

    // 4) mount through the cache
    if run(SYSTEMCTL, &["start", &unit_name(spec)]).is_err() {
        let _ = run("/usr/bin/mount", &[spec.mount]);
    }
    match mount_info(spec.mount) {
        Some((src, _)) if src == format!("/dev/mapper/{}", spec.dm_name) => ActionResult {
            ok: true,
            message: format!(
                "{}: cache activated \u{2014} {} is mounted through {} again. Cached blocks on the SSD were kept, so it starts warm.",
                spec.id, spec.mount, spec.dm_name
            ),
        },
        other => fail(format!(
            "{} exists, but {} is mounted from {} instead of /dev/mapper/{}",
            spec.dm_name,
            spec.mount,
            other.map(|(s, _)| s).unwrap_or_else(|| "nothing".into()),
            spec.dm_name
        )),
    }
}

/// Mount a registered volume at its configured mount point, assembling the dm-cache
/// device first when the cache is enabled but not currently loaded.
fn mount_volume(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if let Some((src, _)) = mount_info(spec.mount) {
        return ActionResult { ok: true, message: format!("{} is already mounted at {} from {}.", spec.id, spec.mount, src) };
    }
    if service_enabled(spec) && run(DMSETUP, &["info", spec.dm_name]).is_err() {
        if let Err(e) = run(SYSTEMCTL, &["start", spec.service]) {
            return fail(format!("could not assemble {} for {}: {}", spec.dm_name, spec.id, first_line(&e)));
        }
    }
    let mut err = String::new();
    if let Err(e) = run(SYSTEMCTL, &["start", &unit_name(spec)]) {
        err = first_line(&e);
    }
    if mount_info(spec.mount).is_none() {
        if let Err(e) = run("/usr/bin/mount", &[spec.mount]) {
            if err.is_empty() {
                err = first_line(&e);
            }
        }
    }
    match mount_info(spec.mount) {
        Some((src, _)) => ActionResult {
            ok: true,
            message: format!("{}: mounted {} from {}.", spec.id, spec.mount, src),
        },
        None => fail(format!(
            "could not mount {} at {}: {}. Check the filesystem (e.g. with an offline fsck) and try again.",
            spec.id,
            spec.mount,
            if err.is_empty() { "mount failed".to_string() } else { err }
        )),
    }
}

/// Unmount a registered volume without tearing down the cache. Dirty write-back
/// blocks are flushed to the HDD first, so the volume can be safely powered off.
fn unmount_volume(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    let Some((src, _)) = mount_info(spec.mount) else {
        return fail(format!("{} is not mounted at {}.", spec.id, spec.mount));
    };
    let through_cache = src == format!("/dev/mapper/{}", spec.dm_name) && run(DMSETUP, &["info", spec.dm_name]).is_ok();
    if through_cache {
        let outcome = match run_cleaner(spec) {
            Ok(o) => o,
            Err(e) => return fail(format!("could not flush dirty blocks before unmounting {}: {}", spec.id, e)),
        };
        if let Some(e) = outcome.restore_error {
            return fail(format!("flush failed, {} left mounted: {e}", spec.id));
        }
        if !outcome.clean {
            return fail(format!(
                "still {} dirty after {:.0} s; {} left mounted \u{2014} try again",
                fmt_mib(outcome.last_dirty_bytes),
                outcome.elapsed.as_secs_f32(),
                spec.id
            ));
        }
    }
    let _ = run(SYSTEMCTL, &["stop", &unit_name(spec)]);
    if mount_info(spec.mount).is_some() {
        let _ = run("/usr/bin/umount", &[spec.mount]);
    }
    if mount_info(spec.mount).is_some() {
        return fail(format!(
            "could not unmount {} \u{2014} something is still using it. Close it and try again.{}",
            spec.mount,
            mount_busy_detail(&spec.mount)
        ));
    }
    ActionResult {
        ok: true,
        message: format!("{}: unmounted {}. Dirty data was flushed to the HDD; Mount brings it back.", spec.id, spec.mount),
    }
}

/// Replace the io-mode token in a dm-cache table, returning (new table, previous mode).
fn replace_mode(table: &str, mode: &str) -> Result<(String, String), String> {
    let tokens: Vec<&str> = table.split_whitespace().collect();
    if tokens.len() < 10 || tokens[2] != "cache" {
        return Err(format!("unexpected dm table: {table}"));
    }
    let Some(pos) = tokens.iter().position(|t| matches!(*t, "writeback" | "writethrough" | "passthrough")) else {
        return Err(format!("no cache mode token in dm table: {table}"));
    };
    let current = tokens[pos].to_string();
    let mut new_tokens = tokens;
    new_tokens[pos] = mode;
    Ok((new_tokens.join(" "), current))
}

/// Write the mode into the systemd unit so the next boot comes up the same way.
fn persist_mode(spec: &VolSpec, mode: &str) -> Result<(), String> {
    let path = format!("{UNIT_DIR}/{}", spec.service);
    let content = fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let mut updated = content.clone();
    let mut changed = false;
    for old in ["writeback", "writethrough", "passthrough"] {
        let needle = format!(" {old} metadata2 ");
        if updated.contains(&needle) {
            updated = updated.replacen(&needle, &format!(" {mode} metadata2 "), 1);
            changed = true;
            break;
        }
    }
    if changed {
        fs::write(&path, updated).map_err(|e| format!("cannot write {path}: {e}"))?;
        let _ = run(SYSTEMCTL, &["daemon-reload"]);
    }
    Ok(())
}

// ---------------------------------------------------------------- status

fn collect_status() -> Status {
    let vols = load_volumes();
    Status {
        timestamp: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
        cache_info: collect_cache_info(),
        volumes: vols.iter().map(collect_volume).collect(),
    }
}

#[derive(Default)]
struct DmParsed {
    block_size_sectors: u64,
    mode: String,
    policy: String,
    cache_used: u64,
    cache_total: u64,
    read_hits: u64,
    read_misses: u64,
    write_hits: u64,
    write_misses: u64,
    demotions: u64,
    promotions: u64,
    dirty: u64,
}

fn parse_pair(s: &str) -> Option<(u64, u64)> {
    let (a, b) = s.split_once('/')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// Parse one line of `dmsetup status` for a cache target.
fn parse_dm_status(line: &str) -> Option<DmParsed> {
    let t: Vec<&str> = line.split_whitespace().collect();
    if t.len() < 23 || t[2] != "cache" {
        return None;
    }
    let (_, cache_total) = parse_pair(t[6])?;
    let (cache_used, _) = parse_pair(t[6])?;
    let n_features: usize = t.get(14)?.parse().ok()?;
    let mut mode = String::new();
    for k in 0..n_features {
        let tok = *t.get(15 + k)?;
        if matches!(tok, "writeback" | "writethrough" | "passthrough") {
            mode = tok.to_string();
        }
    }
    let n_core: usize = t.get(15 + n_features)?.parse().ok()?;
    let policy = (*t.get(15 + n_features + 1 + n_core)?).to_string();
    Some(DmParsed {
        block_size_sectors: t[5].parse().ok()?,
        mode,
        policy,
        cache_used,
        cache_total,
        read_hits: t[7].parse().ok()?,
        read_misses: t[8].parse().ok()?,
        write_hits: t[9].parse().ok()?,
        write_misses: t[10].parse().ok()?,
        demotions: t[11].parse().ok()?,
        promotions: t[12].parse().ok()?,
        dirty: t[13].parse().ok()?,
    })
}

fn read_trim(path: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

/// Partition name ("sda1", "nvme1n1p2") behind a PARTUUID symlink.
fn part_dev(uuid: &str) -> String {
    fs::read_link(format!("/dev/disk/by-partuuid/{uuid}"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

fn block_bytes(dev: &str) -> u64 {
    if dev.is_empty() {
        return 0;
    }
    read_trim(format!("/sys/class/block/{dev}/size"))
        .and_then(|s| s.parse::<u64>().ok())
        .map(|sectors| sectors * 512)
        .unwrap_or(0)
}

fn parent_disk(dev: &str) -> String {
    if dev.starts_with("nvme") || dev.starts_with("mmcblk") {
        if let Some((disk, part)) = dev.rsplit_once('p') {
            if !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()) {
                return disk.to_string();
            }
        }
        dev.to_string()
    } else {
        dev.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()
    }
}

fn disk_model(dev: &str) -> String {
    if dev.is_empty() {
        return String::new();
    }
    let disk = parent_disk(dev);
    read_trim(format!("/sys/class/block/{disk}/device/model")).unwrap_or_default()
}

/// (source, fstype) of the filesystem mounted at `mount`.
fn mount_info(mount: &str) -> Option<(String, String)> {
    let data = fs::read_to_string("/proc/self/mountinfo").ok()?;
    for line in data.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let lf: Vec<&str> = left.split_whitespace().collect();
        if lf.len() < 5 || lf[4] != mount {
            continue;
        }
        let rf: Vec<&str> = right.split_whitespace().collect();
        if rf.len() >= 2 {
            return Some((rf[1].to_string(), rf[0].to_string()));
        }
    }
    None
}

fn fs_usage(mount: &str) -> (u64, u64) {
    let Ok(c_mount) = CString::new(mount) else {
        return (0, 0);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c_mount.as_ptr(), &mut st) };
    if rc != 0 {
        return (0, 0);
    }
    let frsize = st.f_frsize as u64;
    let total = (st.f_blocks as u64).saturating_mul(frsize);
    let free = (st.f_bfree as u64).saturating_mul(frsize);
    (total.saturating_sub(free), total)
}

fn collect_volume(spec: &VolSpec) -> VolumeStatus {
    let origin_dev = part_dev(spec.origin_partuuid);
    let data_dev = part_dev(spec.data_partuuid);
    let mut v = VolumeStatus {
        id: spec.id.to_string(),
        dm_name: spec.dm_name.to_string(),
        mount: spec.mount.to_string(),
        origin_partuuid: spec.origin_partuuid.to_string(),
        cache_data_bytes: block_bytes(&data_dev),
        service_enabled: service_enabled(spec),
        ..Default::default()
    };
    v.origin_dev = if origin_dev.is_empty() { "?".to_string() } else { origin_dev.clone() };
    v.origin_model = disk_model(&origin_dev);
    v.origin_size_bytes = block_bytes(&origin_dev);

    if let Some((source, _fstype)) = mount_info(spec.mount) {
        v.mounted_through_cache = source == format!("/dev/mapper/{}", spec.dm_name);
        v.mount_source = source;
        let (used, total) = fs_usage(spec.mount);
        v.fs_used_bytes = used;
        v.fs_total_bytes = total;
    }

    match run(DMSETUP, &["status", spec.dm_name]) {
        Ok(out) => {
            v.assembled = true;
            match parse_dm_status(out.lines().next().unwrap_or("")) {
                Some(p) => {
                    let bytes_per_block = p.block_size_sectors * 512;
                    v.mode = p.mode;
                    v.policy = p.policy;
                    v.block_size_kb = bytes_per_block / 1024;
                    v.cache_used_blocks = p.cache_used;
                    v.cache_total_blocks = p.cache_total;
                    v.cache_used_bytes = p.cache_used * bytes_per_block;
                    if v.cache_data_bytes == 0 {
                        v.cache_data_bytes = p.cache_total * bytes_per_block;
                    }
                    v.read_hits = p.read_hits;
                    v.read_misses = p.read_misses;
                    v.write_hits = p.write_hits;
                    v.write_misses = p.write_misses;
                    v.demotions = p.demotions;
                    v.promotions = p.promotions;
                    v.dirty_blocks = p.dirty;
                    v.dirty_bytes = p.dirty * bytes_per_block;
                }
                None => v.error = Some("unexpected dmsetup status output".into()),
            }
        }
        Err(e) => {
            v.assembled = false;
            v.error = Some(first_line(&e));
        }
    }
    v
}

fn collect_cache_info() -> CacheInfo {
    let mut info = CacheInfo::default();

    let Some((ctrl, block, model)) = find_cache_disk() else {
        return info;
    };

    info.model = model.trim().to_string();
    info.capacity_bytes = block_bytes(&block);
    if !ctrl.is_empty() {
        info.firmware = read_trim(format!("/sys/class/nvme/{ctrl}/firmware_rev")).unwrap_or_default();
        info.serial = read_trim(format!("/sys/class/nvme/{ctrl}/serial")).unwrap_or_default();
        if let Ok(pci) = fs::canonicalize(format!("/sys/class/nvme/{ctrl}/device")) {
            let speed = read_trim(pci.join("current_link_speed")).unwrap_or_default();
            let width = read_trim(pci.join("current_link_width")).unwrap_or_default();
            if !speed.is_empty() && !width.is_empty() {
                info.link_speed = format!("{} x{}", speed.replace(" PCIe", ""), width);
            }
        }
    } else {
        info.serial = read_trim(format!("/sys/class/block/{block}/device/serial")).unwrap_or_default();
        info.firmware = read_trim(format!("/sys/class/block/{block}/device/rev")).unwrap_or_default();
    }

    if let Some(out) = run_any(SMARTCTL, &["-j", "-a", &format!("/dev/{block}")]) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&out) {
            info.health_ok = v.pointer("/smart_status/passed").and_then(|x| x.as_bool()).unwrap_or(false);
            info.temperature_c = v.pointer("/temperature/current").and_then(|x| x.as_i64());
            let log = v.get("nvme_smart_health_information_log");
            info.percentage_used = log.and_then(|l| l.get("percentage_used")).and_then(|x| x.as_u64());
            info.power_on_hours = log
                .and_then(|l| l.get("power_on_hours"))
                .and_then(|x| x.as_u64())
                .or_else(|| v.get("power_on_hours").and_then(|x| x.as_u64()));
            info.media_errors = log.and_then(|l| l.get("media_errors")).and_then(|x| x.as_u64());
            let tb = |key: &str| -> Option<f64> {
                log.and_then(|l| l.get(key))
                    .and_then(|x| x.as_u64())
                    .map(|units| (units as f64) * 512_000.0 / 1e12)
            };
            info.data_read_tb = tb("data_units_read");
            info.data_written_tb = tb("data_units_written");
        }
    }

    info.cache_data_bytes = load_volumes().iter().map(|s| block_bytes(&part_dev(&s.data_partuuid))).sum();
    info
}

/// (nvme controller like "nvme1" or "" for SATA, block disk like "nvme1n1"/"sdb", model)
/// of the cache drive: an Intel Optane/MEMPEK drive when one is present, otherwise
/// whichever disk currently hosts the registry's cache-data partitions (any SSD/NVMe works).
fn find_cache_disk() -> Option<(String, String, String)> {
    if let Ok(entries) = fs::read_dir("/sys/class/nvme") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let model = read_trim(format!("/sys/class/nvme/{name}/model")).unwrap_or_default();
            let upper = model.to_ascii_uppercase();
            if upper.contains("MEMPEK") || upper.contains("OPTANE") {
                let block = format!("{name}n1");
                if Path::new(&format!("/sys/class/block/{block}")).exists() {
                    return Some((name, block, model));
                }
            }
        }
    }
    for v in load_volumes() {
        let part = part_dev(&v.data_partuuid);
        if part.is_empty() {
            continue;
        }
        let disk = parent_disk(&part);
        if disk.is_empty() || !Path::new(&format!("/sys/class/block/{disk}")).exists() {
            continue;
        }
        let ctrl = if disk.starts_with("nvme") {
            disk.rsplit_once('n').map(|(c, _)| c.to_string()).unwrap_or_default()
        } else {
            String::new()
        };
        let model = if !ctrl.is_empty() {
            read_trim(format!("/sys/class/nvme/{ctrl}/model")).filter(|m| !m.is_empty()).unwrap_or_else(|| disk_model(&disk))
        } else {
            disk_model(&disk)
        };
        if model.is_empty() && ctrl.is_empty() {
            continue;
        }
        return Some((ctrl, disk, model));
    }
    None
}

// ---------------------------------------------------------------- add disk

fn run_stdin(cmd: &str, args: &[&str], input: &str) -> Result<String, String> {
    let mut child = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).map_err(|e| format!("cannot write to {cmd}: {e}"))?;
    }
    let out = child.wait_with_output().map_err(|e| format!("{cmd} failed: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn slugify(s: &str) -> String {
    let mut out = String::new();
    for ch in s.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Mount point of a block device right now, if any.
fn mount_point_of(source: &str) -> Option<String> {
    let data = fs::read_to_string("/proc/self/mountinfo").ok()?;
    for line in data.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let lf: Vec<&str> = left.split_whitespace().collect();
        let rf: Vec<&str> = right.split_whitespace().collect();
        if lf.len() < 5 || rf.len() < 2 {
            continue;
        }
        if rf[1] == source {
            return Some(lf[4].to_string());
        }
    }
    None
}

/// Parent disks that carry the running system (root, /boot, /home, /usr, /var, /etc).
fn system_disk_devs() -> Vec<String> {
    let mut disks: Vec<String> = Vec::new();
    let Ok(data) = fs::read_to_string("/proc/self/mountinfo") else {
        return disks;
    };
    for line in data.lines() {
        let Some((left, right)) = line.split_once(" - ") else { continue };
        let lf: Vec<&str> = left.split_whitespace().collect();
        let rf: Vec<&str> = right.split_whitespace().collect();
        if lf.len() < 5 || rf.len() < 2 {
            continue;
        }
        let mp = lf[4];
        let is_sys = mp == "/" || mp.starts_with("/boot") || mp == "/home" || mp.starts_with("/usr") || mp.starts_with("/var") || mp.starts_with("/etc");
        if !is_sys {
            continue;
        }
        if let Some(dev) = rf[1].strip_prefix("/dev/") {
            if dev.starts_with("mapper/") || dev.starts_with("dm-") {
                continue;
            }
            disks.push(parent_disk(dev));
        }
    }
    disks.sort();
    disks.dedup();
    disks
}

/// (largest free 1 MiB aligned gap in sectors, gap start sector, total sectors) on the cache drive.
fn cache_free_sectors() -> (u64, u64, u64) {
    let Some((_, disk, _)) = find_cache_disk() else {
        return (0, 0, 0);
    };
    let total = read_trim(format!("/sys/class/block/{disk}/size"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mut parts: Vec<(u64, u64)> = Vec::new();
    if let Ok(entries) = fs::read_dir(format!("/sys/class/block/{disk}")) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let base = Path::new("/sys/class/block").join(&name);
            if !base.join("partition").exists() {
                continue;
            }
            let start = read_trim(base.join("start")).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            let size = read_trim(base.join("size")).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
            if size > 0 {
                parts.push((start, size));
            }
        }
    }
    parts.sort();
    const ALIGN: u64 = 2048;
    let mut cursor = 2048u64;
    let end = total.saturating_sub(2048 + 34);
    let mut best = (0u64, 0u64);
    for (start, size) in &parts {
        let gap_start = cursor.div_ceil(ALIGN) * ALIGN;
        if *start > gap_start {
            let len = start - gap_start;
            if len > best.0 {
                best = (len, gap_start);
            }
        }
        cursor = cursor.max(start + size);
    }
    let gap_start = cursor.div_ceil(ALIGN) * ALIGN;
    if end > gap_start {
        let len = end - gap_start;
        if len > best.0 {
            best = (len, gap_start);
        }
    }
    (best.0, best.1, total)
}

/// Everything the GUI's Add Disk dialog needs: free cache space and all recognised disks.
fn collect_choices() -> DiskChoices {
    let vols = load_volumes();
    let cache_disk = find_cache_disk().map(|(_, d, _)| d).unwrap_or_default();
    let (gap_sectors, _, cache_total_sectors) = cache_free_sectors();
    let system_devs = system_disk_devs();
    let mut items: Vec<DiskItem> = Vec::new();

    if let Ok(entries) = fs::read_dir("/sys/class/block") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "zram", "dm-", "sr", "md", "nbd", "mtdblock", "ubi"]
                .iter()
                .any(|p| name.starts_with(p))
            {
                continue;
            }
            let base = Path::new("/sys/class/block").join(&name);
            let is_part = base.join("partition").exists();
            let parent = if is_part {
                parent_disk(&name)
            } else {
                // whole disk: if it has partitions, they are listed on their own
                let has_parts = fs::read_dir(&base)
                    .map(|rd| {
                        rd.flatten().any(|c| {
                            let n = c.file_name().to_string_lossy().into_owned();
                            Path::new("/sys/class/block").join(&n).join("partition").exists()
                        })
                    })
                    .unwrap_or(false);
                if has_parts {
                    continue;
                }
                name.clone()
            };
            if parent == cache_disk || name == cache_disk {
                continue;
            }
            // the whole disk that backs the cache drive is never a candidate
            if find_cache_disk().map(|(_, d, _)| d) == Some(parent.clone()) {
                continue;
            }

            let path = format!("/dev/{name}");
            let fs_type = run(BLKID, &["-o", "value", "-s", "TYPE", &path]).unwrap_or_default();
            let label = run(BLKID, &["-o", "value", "-s", "LABEL", &path]).unwrap_or_default();
            let mount = mount_point_of(&path).unwrap_or_default();
            let model = disk_model(&name);
            let size_bytes = block_bytes(&name);
            let cached = vols.iter().find(|v| part_dev(&v.origin_partuuid) == name).map(|v| v.id);

            let (state, detail): (&str, String) = if let Some(vid) = cached {
                ("cached", format!("Already cached as \u{201c}{vid}\u{201d}"))
            } else if !is_part {
                ("unsupported", "Whole disk without partitions \u{2014} create a partition first".to_string())
            } else if system_devs.contains(&parent) || system_devs.contains(&name) {
                ("system", "System disk \u{2014} not eligible for caching".to_string())
            } else if fs_type.is_empty() {
                ("unsupported", "No filesystem detected \u{2014} format it first".to_string())
            } else if matches!(fs_type.as_str(), "swap" | "LVM2_member" | "crypto_LUKS" | "linux_raid_member") {
                ("unsupported", format!("{fs_type} is not a regular filesystem"))
            } else if !mount.is_empty() {
                if mount.starts_with("/mnt/") || mount.starts_with("/media/") || mount.starts_with("/run/media/") {
                    ("needs_unmount", format!("Mounted at {mount} \u{2014} it will be unmounted briefly while adding"))
                } else {
                    ("system", format!("Mounted at {mount} \u{2014} system location, not eligible"))
                }
            } else {
                ("available", "Not mounted \u{2014} ready to add".to_string())
            };

            items.push(DiskItem {
                dev: name.clone(),
                path,
                model,
                size_bytes,
                fs: fs_type,
                label,
                mount,
                state: state.to_string(),
                detail,
            });
        }
    }

    let rank = |s: &str| match s {
        "available" => 0,
        "needs_unmount" => 1,
        "cached" => 2,
        "unsupported" => 3,
        _ => 4,
    };
    items.sort_by(|a, b| rank(&a.state).cmp(&rank(&b.state)).then(a.dev.cmp(&b.dev)));

    DiskChoices {
        cache_free_bytes: gap_sectors * 512,
        cache_total_bytes: cache_total_sectors * 512,
        cache_data_bytes: vols.iter().map(|v| block_bytes(&part_dev(&v.data_partuuid))).sum(),
        items,
    }
}

fn zero_head(dev: &str, bytes: u64) -> Result<(), String> {
    let mut f = fs::OpenOptions::new().write(true).open(dev).map_err(|e| format!("cannot open {dev}: {e}"))?;
    let zeros = vec![0u8; 1024 * 1024];
    let mut left = bytes;
    while left > 0 {
        let n = left.min(zeros.len() as u64) as usize;
        f.write_all(&zeros[..n]).map_err(|e| format!("cannot zero {dev}: {e}"))?;
        left -= n as u64;
    }
    f.sync_all().map_err(|e| format!("cannot sync {dev}: {e}"))
}

fn dev_unit(uuid: &str) -> String {
    format!("dev-disk-by\\x2dpartuuid-{}.device", uuid.replace('-', "\\x2d"))
}

fn write_unit_file(spec: &VolSpec, origin_sectors: u64, meta_partuuid: &str) -> Result<String, String> {
    let mu = dev_unit(meta_partuuid);
    let du = dev_unit(&spec.data_partuuid);
    let ou = dev_unit(&spec.origin_partuuid);
    let text = format!(
        "[Unit]\nDescription=TCache write-back cache for {} (added from the TCache app)\nDefaultDependencies=no\nRequires={mu} {du} {ou}\nAfter={mu} {du} {ou}\nBefore=local-fs-pre.target umount.target\nConflicts=umount.target\n\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStartPre=/usr/bin/modprobe -a dm_cache dm_cache_smq\nExecStart=/usr/bin/dmsetup create {dm} --table \"0 {sectors} cache /dev/disk/by-partuuid/{meta} /dev/disk/by-partuuid/{data} /dev/disk/by-partuuid/{origin} 128 2 writeback metadata2 smq 0\"\n\n[Install]\nWantedBy=local-fs.target\n",
        spec.mount,
        dm = spec.dm_name,
        sectors = origin_sectors,
        meta = meta_partuuid,
        data = spec.data_partuuid,
        origin = spec.origin_partuuid
    );
    let path = format!("{UNIT_DIR}/{}", spec.service);
    fs::write(&path, text).map_err(|e| format!("cannot write {path}: {e}"))?;
    Ok(path)
}

/// Look up the (node, PARTUUID) of two freshly appended cache partitions by GPT name.
fn sfdisk_partition_lookup(cache_dev: &str, meta_name: &str, data_name: &str) -> Option<(String, String, String, String)> {
    let out = run(SFDISK, &["--json", cache_dev]).ok()?;
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    let parts = v.pointer("/partitiontable/partitions")?.as_array()?;
    let find = |name: &str| -> Option<(String, String)> {
        parts
            .iter()
            .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))
            .and_then(|p| {
                let node = p.get("node")?.as_str()?.to_string();
                let uuid = p.get("uuid")?.as_str()?.to_lowercase();
                Some((node, uuid))
            })
    };
    let (mnode, muuid) = find(meta_name)?;
    let (dnode, duuid) = find(data_name)?;
    Some((mnode, muuid, dnode, duuid))
}

/// Delete only the partitions with the given GPT names (rollback for a failed add-disk).
fn remove_new_partitions(cache_dev: &str, names: &[&str]) {
    let Ok(out) = run(SFDISK, &["--json", cache_dev]) else { return };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&out) else { return };
    let Some(parts) = v.pointer("/partitiontable/partitions").and_then(|p| p.as_array()) else { return };
    let mut nums: Vec<String> = Vec::new();
    for p in parts {
        let Some(name) = p.get("name").and_then(|n| n.as_str()) else { continue };
        if names.contains(&name) {
            if let Some(node) = p.get("node").and_then(|n| n.as_str()) {
                if let Some(dev) = node.rsplit('/').next() {
                    if let Some(num) = read_trim(format!("/sys/class/block/{dev}/partition")) {
                        nums.push(num);
                    }
                }
            }
        }
    }
    if nums.is_empty() {
        return;
    }
    let mut args: Vec<&str> = vec!["--delete", cache_dev];
    for n in &nums {
        args.push(n.as_str());
    }
    let _ = run(SFDISK, &args);
    let _ = run("/usr/bin/partprobe", &[cache_dev]);
    let _ = run("/usr/bin/udevadm", &["settle"]);
}

/// Attach a new disk to the cache: carve a metadata + cache-data slice from the
/// largest free gap on the cache drive, create the systemd unit and fstab entry, register
/// the volume and mount it through the cache. Rolls everything back on failure.
fn add_disk(dev_arg: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let dev = dev_arg.trim().trim_start_matches("/dev/").to_string();
    if dev.is_empty() || !dev.chars().all(|c| c.is_ascii_alphanumeric()) {
        return fail(format!("invalid device '{dev_arg}'"));
    }
    let choices = collect_choices();
    let Some(item) = choices.items.iter().find(|i| i.dev == dev).cloned() else {
        return fail(format!("/dev/{dev} is not a recognised disk partition"));
    };
    if item.state != "available" && item.state != "needs_unmount" {
        return fail(format!("/dev/{dev} cannot be added: {}", item.detail));
    }
    let original_vols = load_volumes();

    // choose id + mount point
    let mut id = item.mount.strip_prefix("/mnt/").map(slugify).filter(|s| !s.is_empty()).unwrap_or_default();
    if id.is_empty() {
        id = slugify(&item.label);
    }
    if id.is_empty() {
        id = slugify(&dev);
    }
    if id.is_empty() {
        id = "disk".into();
    }
    id.truncate(16);
    let id = id.trim_matches('-').to_string();
    if id.is_empty() {
        return fail("cannot derive a volume name from the disk".into());
    }
    let mut unique = id.clone();
    let mut n = 2;
    while original_vols.iter().any(|v| v.id == unique) {
        unique = format!("{id}-{n}");
        n += 1;
    }
    let id = unique;
    let mount = if item.mount.starts_with("/mnt/") && !original_vols.iter().any(|v| v.mount == item.mount) {
        item.mount.clone()
    } else {
        format!("/mnt/{id}")
    };
    let dm_name = format!("{id}-cache");
    let service = format!("dm-cache-{id}.service");
    let origin_partuuid = run(BLKID, &["-s", "PARTUUID", "-o", "value", &format!("/dev/{dev}")]).unwrap_or_default().to_lowercase();
    if origin_partuuid.is_empty() {
        return fail(format!("/dev/{dev} has no PARTUUID; create a normal partition first"));
    }
    let origin_sectors = read_trim(format!("/sys/class/block/{dev}/size"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    if origin_sectors == 0 {
        return fail(format!("cannot read the size of /dev/{dev}"));
    }

    const META_SECTORS: u64 = 262_144; // 128 MiB metadata
    const MIN_DATA_SECTORS: u64 = 2_097_152; // 1 GiB minimum cache data
    let (gap_sectors, gap_start, _) = cache_free_sectors();
    if gap_sectors < META_SECTORS + MIN_DATA_SECTORS {
        return fail(format!(
            "No free space on the cache drive for a new cache slice: {} free, a slice needs 128 MiB metadata + at least 1 GiB cache data. All slices are already assigned to existing volumes.",
            fmt_mib(gap_sectors * 512)
        ));
    }
    let data_sectors = ((gap_sectors - META_SECTORS) / 2048) * 2048;
    let data_start = gap_start + META_SECTORS;

    // unmount first, so an early failure changes nothing
    if !item.mount.is_empty() {
        let _ = run("/usr/bin/umount", &[item.mount.as_str()]);
        if mount_point_of(&format!("/dev/{dev}")).is_some() {
            return fail(format!("could not unmount {} - something is using it. Nothing was changed.{}", item.mount, mount_busy_detail(&item.mount)));
        }
    }
    let remount_old = || {
        if !item.mount.is_empty() {
            let _ = run("/usr/bin/mount", &[item.mount.as_str()]);
        }
    };

    let Some((_, cache_disk, _)) = find_cache_disk() else {
        remount_old();
        return fail("Cache drive not found".into());
    };
    let cache_dev = format!("/dev/{cache_disk}");
    let meta_name = format!("tcache-meta-{id}");
    let data_name = format!("tcache-data-{id}");
    let script = format!(
        "start={gap_start}, size={META_SECTORS}, name=\"{meta_name}\", type=linux\nstart={data_start}, size={data_sectors}, name=\"{data_name}\", type=linux\n"
    );
    if let Err(e) = run_stdin(SFDISK, &["--append", &cache_dev], &script) {
        remount_old();
        return fail(format!("could not append partitions to the cache drive: {} - nothing was changed", first_line(&e)));
    }
    let _ = run("/usr/bin/partprobe", &[&cache_dev]);
    let _ = run("/usr/bin/udevadm", &["settle"]);

    // From here on, any failure rolls the whole add back.
    let rollback = || {
        let _ = run(SYSTEMCTL, &["stop", &format!("mnt-{id}.mount")]);
        let _ = run(DMSETUP, &["remove", &dm_name]);
        let _ = run(SYSTEMCTL, &["disable", &service]);
        let _ = fs::remove_file(format!("{UNIT_DIR}/{service}"));
        let _ = fstab_remove_mount(&mount);
        let _ = save_volumes(&original_vols);
        let _ = run(SYSTEMCTL, &["daemon-reload"]);
        remove_new_partitions(&cache_dev, &[meta_name.as_str(), data_name.as_str()]);
        remount_old();
    };

    let Some((meta_dev, meta_uuid, _data_dev_node, data_uuid)) = sfdisk_partition_lookup(&cache_dev, &meta_name, &data_name) else {
        rollback();
        return fail("partitions were added but could not be read back from sfdisk; changes were rolled back".into());
    };
    if let Err(e) = zero_head(&meta_dev, 16 * 1024 * 1024) {
        rollback();
        return fail(format!("{e}; changes were rolled back"));
    }
    let fs_type = item.fs.clone();
    let spec = VolSpec {
        id: leak(id.clone()),
        dm_name: leak(dm_name.clone()),
        mount: leak(mount.clone()),
        origin_partuuid: leak(origin_partuuid.clone()),
        data_partuuid: leak(data_uuid.clone()),
        service: leak(service.clone()),
        fs_type: leak(fs_type.clone()),
    };
    if let Err(e) = write_unit_file(&spec, origin_sectors, &meta_uuid) {
        rollback();
        return fail(format!("{e}; changes were rolled back"));
    }
    if let Err(e) = fstab_set_mount(&spec, true) {
        rollback();
        return fail(format!("{e}; changes were rolled back"));
    }
    let mut new_vols = original_vols.clone();
    new_vols.push(spec.clone());
    if let Err(e) = save_volumes(&new_vols) {
        rollback();
        return fail(format!("{e}; changes were rolled back"));
    }
    let _ = run(SYSTEMCTL, &["daemon-reload"]);
    if let Err(e) = run(SYSTEMCTL, &["enable", &service]) {
        rollback();
        return fail(format!("could not enable {service}: {}; changes were rolled back", first_line(&e)));
    }
    if let Err(e) = run(SYSTEMCTL, &["start", &service]) {
        rollback();
        return fail(format!("could not start {service}: {}; changes were rolled back", first_line(&e)));
    }
    if run(SYSTEMCTL, &["start", &format!("mnt-{id}.mount")]).is_err() {
        let _ = run("/usr/bin/mount", &[mount.as_str()]);
    }
    let mounted_ok = mount_info(&mount).map(|(src, _)| src == format!("/dev/mapper/{dm_name}")).unwrap_or(false);
    if !mounted_ok {
        rollback();
        return fail(format!("the cache device was built but {mount} could not be mounted (filesystem type '{fs_type}' may not be mountable); changes were rolled back"));
    }
    ActionResult {
        ok: true,
        message: format!(
            "{id}: /dev/{dev} is now cached by the cache drive ({:.2} GiB cache slice) and mounted at {mount}. It will come back automatically on every boot.",
            data_sectors as f64 * 512.0 / 1024.0 / 1024.0 / 1024.0
        ),
    }
}

// ---------------------------------------------------------------- first setup

fn disk_has_partitions(disk: &str) -> bool {
    fs::read_dir(format!("/sys/class/block/{disk}"))
        .map(|rd| {
            rd.flatten().any(|c| {
                let n = c.file_name().to_string_lossy().into_owned();
                n != disk && Path::new("/sys/class/block").join(&n).join("partition").exists()
            })
        })
        .unwrap_or(false)
}

/// Candidates for the first-setup wizard: whole SSD/NVMe drives that could become the
/// cache, and uncached data partitions that could be accelerated.
fn collect_setup_candidates() -> SetupCandidates {
    let vols = load_volumes();
    let system_devs = system_disk_devs();
    let mut used: std::collections::BTreeMap<String, Vec<String>> = std::collections::BTreeMap::new();
    for v in &vols {
        let d = part_dev(&v.data_partuuid);
        if !d.is_empty() {
            used.entry(parent_disk(&d)).or_default().push(v.id.to_string());
        }
    }

    let mut cache_disks: Vec<CacheDiskItem> = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/class/block") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "zram", "dm-", "sr", "md", "nbd", "mtdblock", "ubi"].iter().any(|p| name.starts_with(p)) {
                continue;
            }
            let base = Path::new("/sys/class/block").join(&name);
            if base.join("partition").exists() {
                continue; // whole disks only
            }
            let rotational = read_trim(base.join("queue/rotational")).unwrap_or_default();
            if rotational != "0" {
                continue; // only SSDs / NVMe can act as the cache drive
            }
            let path = format!("/dev/{name}");
            let model = disk_model(&name);
            let size_bytes = block_bytes(&name);
            let my_vols = used.get(&name).cloned().unwrap_or_default();
            let has_parts = disk_has_partitions(&name);
            let mounted_any = mount_point_of(&path).is_some()
                || fs::read_dir(&base)
                    .map(|rd| {
                        rd.flatten().any(|c| {
                            let n = c.file_name().to_string_lossy().into_owned();
                            n != name && mount_point_of(&format!("/dev/{n}")).is_some()
                        })
                    })
                    .unwrap_or(false);
            let data_on_disk = if has_parts {
                fs::read_dir(&base)
                    .map(|rd| {
                        rd.flatten().any(|c| {
                            let n = c.file_name().to_string_lossy().into_owned();
                            if n == name {
                                return false;
                            }
                            !run(BLKID, &["-o", "value", "-s", "TYPE", &format!("/dev/{n}")]).unwrap_or_default().is_empty()
                        })
                    })
                    .unwrap_or(false)
            } else {
                !run(BLKID, &["-o", "value", "-s", "TYPE", &path]).unwrap_or_default().is_empty()
            };

            let (state, detail): (&str, String) = if !my_vols.is_empty() {
                ("in_use", format!("In use by {} cache volume(s): {}", my_vols.len(), my_vols.join(", ")))
            } else if system_devs.contains(&name) {
                ("system", "System disk \u{2014} not eligible".to_string())
            } else if mounted_any {
                ("in_use", "Has a mounted filesystem \u{2014} not eligible".to_string())
            } else if data_on_disk {
                ("has_data", "Contains filesystems; erasing would destroy that data".to_string())
            } else if size_bytes < 3 * 1024 * 1024 * 1024 {
                ("too_small", "Too small for a cache (needs at least 3 GiB)".to_string())
            } else {
                (
                    "ready",
                    if has_parts {
                        "Unmounted, no filesystems \u{2014} ready to erase and partition".to_string()
                    } else {
                        "Empty \u{2014} ready to erase and partition".to_string()
                    },
                )
            };
            cache_disks.push(CacheDiskItem { dev: name.clone(), path, model, size_bytes, state: state.to_string(), detail, volumes: my_vols });
        }
    }
    let rank = |s: &str| match s {
        "ready" => 0,
        "in_use" => 1,
        "system" => 2,
        "has_data" => 3,
        _ => 4,
    };
    cache_disks.sort_by(|a, b| rank(&a.state).cmp(&rank(&b.state)).then(a.dev.cmp(&b.dev)));

    let targets = collect_choices()
        .items
        .into_iter()
        .filter(|i| i.state == "available" || i.state == "needs_unmount")
        .collect();
    SetupCandidates { cache_disks, targets }
}

/// First-time setup: wipe `cache_dev` (an empty SSD/NVMe), partition it into one
/// metadata + cache-data pair per target, then attach every target partition to its
/// cache slice without formatting it. Rolls everything back on failure.
fn setup(cache_arg: &str, targets_arg: &str, sizes_arg: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let cache_dev = cache_arg.trim().trim_start_matches("/dev/").to_string();
    if cache_dev.is_empty() || !cache_dev.chars().all(|c| c.is_ascii_alphanumeric()) {
        return fail(format!("invalid cache device '{cache_arg}'"));
    }
    let mut target_devs: Vec<String> = Vec::new();
    for t in targets_arg.split(',').map(|t| t.trim().trim_start_matches("/dev/").to_string()).filter(|t| !t.is_empty()) {
        if !t.chars().all(|c| c.is_ascii_alphanumeric()) {
            return fail(format!("invalid target device '{t}'"));
        }
        if !target_devs.contains(&t) {
            target_devs.push(t);
        }
    }
    if target_devs.is_empty() {
        return fail("no disks selected to cache".into());
    }
    if target_devs.len() > 8 {
        return fail("at most 8 disks can be cached at once".into());
    }

    let cand = collect_setup_candidates();
    let Some(disk) = cand.cache_disks.iter().find(|d| d.dev == cache_dev) else {
        return fail(format!("/dev/{cache_dev} is not an SSD or NVMe disk"));
    };
    if disk.state != "ready" {
        return fail(format!("/dev/{cache_dev} cannot be used as cache drive: {}", disk.detail));
    }
    let mut infos: Vec<(String, String, String, String, String, u64)> = Vec::new(); // dev, fs, label, mount, partuuid, sectors
    for t in &target_devs {
        let Some(item) = cand.targets.iter().find(|i| &i.dev == t) else {
            return fail(format!("/dev/{t} is not an available uncached partition"));
        };
        if item.state != "available" && item.state != "needs_unmount" {
            return fail(format!("/dev/{t} cannot be cached: {}", item.detail));
        }
        if item.fs.is_empty() {
            return fail(format!("/dev/{t} has no filesystem"));
        }
        let partuuid = run(BLKID, &["-s", "PARTUUID", "-o", "value", &format!("/dev/{t}")]).unwrap_or_default().to_lowercase();
        if partuuid.is_empty() {
            return fail(format!("/dev/{t} has no PARTUUID; create a normal partition first"));
        }
        let sectors = read_trim(format!("/sys/class/block/{t}/size")).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        if sectors == 0 {
            return fail(format!("cannot read the size of /dev/{t}"));
        }
        infos.push((t.clone(), item.fs.clone(), item.label.clone(), item.mount.clone(), partuuid, sectors));
    }

    const META: u64 = SETUP_META;
    const MIN_DATA: u64 = SETUP_MIN_DATA;
    let _ = MIN_DATA;
    let total_sectors = disk.size_bytes / 512;
    let first = 2048u64;
    let last_usable = total_sectors.saturating_sub(2048 + 34);
    let n = infos.len() as u64;
    let usable = last_usable.saturating_sub(first);
    let pool_sectors = usable.saturating_sub(n * META);
    let sizes_mib = match parse_sizes(sizes_arg, infos.len()) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let data_sectors = match allocate_data_sectors(pool_sectors, infos.len(), &sizes_mib) {
        Ok(v) => v,
        Err(e) => return fail(format!("{} (/dev/{cache_dev})", e)),
    };

    let original_vols = load_volumes();
    // derive id + mount for every target; reject collisions with existing volumes
    let mut specs_meta: Vec<(String, String, String, String, String)> = Vec::new(); // id, mount, dm, service, fs
    let mut ids: Vec<String> = original_vols.iter().map(|v| v.id.to_string()).collect();
    let mut mounts: Vec<String> = original_vols.iter().map(|v| v.mount.to_string()).collect();
    for (i, (dev, fs, label, mount, _pu, _sec)) in infos.iter().enumerate() {
        let mut id = mount.strip_prefix("/mnt/").map(slugify).filter(|s| !s.is_empty()).unwrap_or_default();
        if id.is_empty() {
            id = slugify(label);
        }
        if id.is_empty() {
            id = slugify(dev);
        }
        if id.is_empty() {
            id = format!("disk{}", i + 1);
        }
        id.truncate(16);
        let base = id.trim_matches('-').to_string();
        let base = if base.is_empty() { format!("disk{}", i + 1) } else { base };
        let mut unique = base.clone();
        let mut k = 2;
        while ids.contains(&unique) {
            unique = format!("{base}-{k}");
            k += 1;
        }
        let mnt = if mount.starts_with("/mnt/") && !mounts.contains(mount) { mount.clone() } else { format!("/mnt/{unique}") };
        ids.push(unique.clone());
        mounts.push(mnt.clone());
        specs_meta.push((unique.clone(), mnt, format!("{unique}-cache"), format!("dm-cache-{unique}.service"), fs.clone()));
    }

    // 1) unmount the targets first so an early failure changes nothing
    let mut remount_old: Vec<(String, String)> = Vec::new();
    let remount_all = |list: &Vec<(String, String)>| {
        for (d, m) in list.iter().rev() {
            let _ = run("/usr/bin/mount", &[d.as_str(), m.as_str()]);
        }
    };
    for (dev, _fs, _label, mount, _pu, _sec) in infos.iter() {
        if !mount.is_empty() {
            let _ = run("/usr/bin/umount", &[mount.as_str()]);
            if mount_point_of(&format!("/dev/{dev}")).is_some() {
                remount_all(&remount_old);
                return fail(format!("could not unmount {} - something is using it. Nothing was changed.{}", mount, mount_busy_detail(mount)));
            }
            remount_old.push((format!("/dev/{dev}"), mount.clone()));
        }
    }

    // 2) partition the cache disk: metadata + data slice per target
    let cache_path = format!("/dev/{cache_dev}");
    let mut script = String::from("label: gpt\n");
    let mut cursor = first;
    let mut part_names: Vec<(String, String)> = Vec::new();
    for (i, _) in infos.iter().enumerate() {
        let id = &specs_meta[i].0;
        let meta_name = format!("tcache-meta-{id}");
        let data_name = format!("tcache-data-{id}");
        script.push_str(&format!("start={cursor}, size={META}, name=\"{meta_name}\", type=linux\n"));
        cursor += META;
        script.push_str(&format!("start={cursor}, size={}, name=\"{data_name}\", type=linux\n", data_sectors[i]));
        cursor += data_sectors[i];
        part_names.push((meta_name, data_name));
    }
    if let Err(e) = run_stdin(SFDISK, &["--wipe", "always", "--wipe-partitions", "always", &cache_path], &script) {
        remount_all(&remount_old);
        return fail(format!("could not partition {cache_path}: {} - nothing was changed", first_line(&e)));
    }
    let _ = run("/usr/bin/partprobe", &[&cache_path]);
    let _ = run("/usr/bin/udevadm", &["settle"]);

    // 3) write units, fstab entries and the volume registry
    let cleanup = |specs: &Vec<VolSpec>, original: &Vec<VolSpec>| {
        for s in specs.iter().rev() {
            let _ = run(SYSTEMCTL, &["stop", &format!("mnt-{}.mount", s.id)]);
            let _ = run(DMSETUP, &["remove", s.dm_name]);
            let _ = run(SYSTEMCTL, &["disable", s.service]);
            let _ = fs::remove_file(format!("{UNIT_DIR}/{}", s.service));
            let _ = fstab_remove_mount(s.mount);
        }
        let _ = save_volumes(original);
        let _ = run(SYSTEMCTL, &["daemon-reload"]);
        // leave the cache disk empty again
        let _ = run("/usr/bin/wipefs", &["-a", &cache_path]);
        let _ = run("/usr/bin/partprobe", &[&cache_path]);
        let _ = run("/usr/bin/udevadm", &["settle"]);
        remount_all(&remount_old);
    };

    let mut created: Vec<VolSpec> = Vec::new();
    for (i, (_dev, _fs, _label, _mount, partuuid, sectors)) in infos.iter().enumerate() {
        let (meta_name, data_name) = &part_names[i];
        let Some((meta_node, meta_uuid, _dnode, data_uuid)) = sfdisk_partition_lookup(&cache_path, meta_name, data_name) else {
            cleanup(&created, &original_vols);
            return fail("the cache disk was partitioned but the new partitions could not be read back; changes were rolled back".into());
        };
        if let Err(e) = zero_head(&meta_node, 16 * 1024 * 1024) {
            cleanup(&created, &original_vols);
            return fail(format!("{e}; changes were rolled back"));
        }
        let (id, mnt, dm_name, service, fs) = &specs_meta[i];
        let spec = VolSpec {
            id: leak(id.clone()),
            dm_name: leak(dm_name.clone()),
            mount: leak(mnt.clone()),
            origin_partuuid: leak(partuuid.clone()),
            data_partuuid: leak(data_uuid.clone()),
            service: leak(service.clone()),
            fs_type: leak(fs.clone()),
        };
        if let Err(e) = write_unit_file(&spec, *sectors, &meta_uuid) {
            cleanup(&created, &original_vols);
            return fail(format!("{e}; changes were rolled back"));
        }
        if let Err(e) = fstab_set_mount(&spec, true) {
            cleanup(&created, &original_vols);
            return fail(format!("{e}; changes were rolled back"));
        }
        created.push(spec);
    }
    let mut new_vols = original_vols.clone();
    new_vols.extend(created.iter().cloned());
    if let Err(e) = save_volumes(&new_vols) {
        cleanup(&created, &original_vols);
        return fail(format!("{e}; changes were rolled back"));
    }
    let _ = run(SYSTEMCTL, &["daemon-reload"]);

    // 4) enable, build and mount every new cache volume
    let mut lines: Vec<String> = Vec::new();
    for s in &created {
        if let Err(e) = run(SYSTEMCTL, &["enable", s.service]) {
            cleanup(&created, &original_vols);
            return fail(format!("could not enable {}: {}; changes were rolled back", s.service, first_line(&e)));
        }
        if let Err(e) = run(SYSTEMCTL, &["start", s.service]) {
            cleanup(&created, &original_vols);
            return fail(format!("could not start {}: {}; changes were rolled back", s.service, first_line(&e)));
        }
        if run(SYSTEMCTL, &["start", &format!("mnt-{}.mount", s.id)]).is_err() {
            let _ = run("/usr/bin/mount", &[s.mount]);
        }
        let ok = mount_info(s.mount).map(|(src, _)| src == format!("/dev/mapper/{}", s.dm_name)).unwrap_or(false);
        if !ok {
            cleanup(&created, &original_vols);
            return fail(format!(
                "{} could not be mounted through the cache (filesystem type '{}' may not be mountable); changes were rolled back",
                s.mount, s.fs_type
            ));
        }
        let origin_dev = part_dev(&s.origin_partuuid);
        lines.push(format!(
            "{}: /dev/{} ({}) \u{2192} {} \u{00b7} {:.2} GiB slice",
            s.id, origin_dev, s.fs_type, s.mount, data_sectors[created.iter().position(|c| c.id == s.id).unwrap_or(0)] as f64 * 512.0 / 1024.0 / 1024.0 / 1024.0
        ));
    }
    ActionResult {
        ok: true,
        message: format!(
            "Setup complete: {} volume(s) cached on /dev/{cache_dev} ({}). {}. Every volume comes up cached on boot.",
            created.len(),
            fmt_mib(disk.size_bytes),
            lines.join("; ")
        ),
    }
}

// ---------------------------------------------------------------- disks page

/// Run a command and return stdout even when it exits non-zero (smartctl uses a
/// non-zero exit status as a bit mask of warnings while still printing full JSON).
fn run_any(cmd: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(cmd).args(args).output().ok()?;
    let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if out.is_empty() { None } else { Some(out) }
}

/// (health, health_detail, temperature_c, power_on_hours) for a whole disk.
fn smart_health(disk: &str) -> (String, String, Option<i64>, Option<u64>, [u64; 4]) {
    let Some(out) = run_any(SMARTCTL, &["-j", "-H", "-A", "-i", &format!("/dev/{disk}")]) else {
        return ("unknown".to_string(), "SMART data not available".to_string(), None, None, [0; 4]);
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&out) else {
        return ("unknown".to_string(), "SMART data not available".to_string(), None, None, [0; 4]);
    };
    let mut counters = [0u64; 4]; // reallocated, pending, uncorrectable, media errors
    let passed = v.pointer("/smart_status/passed").and_then(|x| x.as_bool());
    let temperature_c = v.pointer("/temperature/current").and_then(|x| x.as_i64());
    let mut poh = v.get("power_on_hours").and_then(|x| x.as_u64());
    let mut notes: Vec<String> = Vec::new();
    let health = match passed {
        Some(true) => "passed".to_string(),
        Some(false) => "failed".to_string(),
        None => "unknown".to_string(),
    };
    let mut headline = match health.as_str() {
        "passed" => "SMART passed".to_string(),
        "failed" => "SMART FAILED".to_string(),
        _ => "SMART not reported".to_string(),
    };
    if let Some(log) = v.get("nvme_smart_health_information_log") {
        if let Some(pct) = log.get("percentage_used").and_then(|x| x.as_u64()) {
            notes.push(format!("{pct}% life used"));
        }
        if let Some(me) = log.get("media_errors").and_then(|x| x.as_u64()) {
            counters[3] = me;
            if me > 0 {
                notes.push(format!("{me} media errors"));
            }
        }
        if poh.is_none() {
            poh = log.get("power_on_hours").and_then(|x| x.as_u64());
        }
    }
    if let Some(table) = v.pointer("/ata_smart_attributes/table").and_then(|x| x.as_array()) {
        let attr = |id: u64| -> Option<u64> {
            table
                .iter()
                .find(|a| a.get("id").and_then(|x| x.as_u64()) == Some(id))
                .and_then(|a| a.pointer("/raw/value"))
                .and_then(|x| x.as_u64())
        };
        if poh.is_none() {
            poh = attr(9);
        }
        if let Some(n) = attr(5) {
            counters[0] = n;
            if n > 0 {
                notes.push(format!("{n} reallocated sectors"));
            }
        }
        if let Some(n) = attr(197) {
            counters[1] = n;
            if n > 0 {
                notes.push(format!("{n} pending sectors"));
            }
        }
        if let Some(n) = attr(198) {
            counters[2] = n;
            if n > 0 {
                notes.push(format!("{n} uncorrectable sectors"));
            }
        }
    }
    if !notes.is_empty() {
        headline = format!("{} \u{00b7} {}", headline, notes.join(" \u{00b7} "));
    }
    (health, headline, temperature_c, poh, counters)
}

/// Free/total bytes of an unmounted ext2/3/4 filesystem via tune2fs.
fn ext_free_bytes(dev: &str) -> (u64, u64) {
    let Some(out) = run_any(TUNE2FS, &["-l", &format!("/dev/{dev}")]) else { return (0, 0) };
    let mut blocks = 0u64;
    let mut free_blocks = 0u64;
    let mut block_size = 0u64;
    for line in out.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let n = v.trim().parse::<u64>().unwrap_or(0);
        match k.trim() {
            "Block count" => blocks = n,
            "Free blocks" => free_blocks = n,
            "Block size" => block_size = n,
            _ => {}
        }
    }
    let total = blocks.saturating_mul(block_size);
    let free = free_blocks.saturating_mul(block_size).min(total);
    (total.saturating_sub(free), free)
}

/// Everything the Disks page shows: every physical disk with SMART health and its
/// partitions with role, mount point and free space. Read-only.
fn collect_disks() -> DiskReport {
    let vols = load_volumes();
    let cache_disk = find_cache_disk().map(|(_, d, _)| d).unwrap_or_default();
    let system_devs = system_disk_devs();
    let (gap_sectors, _, _) = cache_free_sectors();
    let mut disks: Vec<DiskInfo> = Vec::new();

    let Some(out) = run_any(LSBLK, &["-J", "-b", "-o", "NAME,TYPE,SIZE,MODEL,SERIAL,ROTA,TRAN,MOUNTPOINT,FSTYPE,LABEL,PARTLABEL"]) else {
        return DiskReport { disks, cache_free_bytes: gap_sectors * 512 };
    };
    let Ok(root) = serde_json::from_str::<serde_json::Value>(&out) else {
        return DiskReport { disks, cache_free_bytes: gap_sectors * 512 };
    };
    let text = |v: &serde_json::Value, key: &str| -> String {
        v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
    };

    for b in root.get("blockdevices").and_then(|x| x.as_array()).into_iter().flatten() {
        let name = text(b, "name");
        if text(b, "type") != "disk" || name.is_empty() {
            continue;
        }
        if ["zram", "loop", "ram", "sr", "md", "nbd", "mtdblock", "ubi"].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let size_bytes = b.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
        if size_bytes == 0 {
            continue;
        }
        let transport = text(b, "tran");
        let rota = b.get("rota").and_then(|x| x.as_bool()).unwrap_or(false);
        let kind = if transport == "nvme" {
            "NVMe"
        } else if rota {
            "HDD"
        } else {
            "SSD"
        };
        let role = if name == cache_disk {
            "cache"
        } else if system_devs.contains(&name) {
            "system"
        } else {
            "data"
        };
        let (health, health_detail, temperature_c, power_on_hours, counters) = smart_health(&name);

        let mut partitions: Vec<PartInfo> = Vec::new();
        for k in b.get("children").and_then(|x| x.as_array()).into_iter().flatten() {
            if text(k, "type") != "part" {
                continue;
            }
            let pname = text(k, "name");
            if pname.is_empty() {
                continue;
            }
            let psize = k.get("size").and_then(|x| x.as_u64()).unwrap_or(0);
            let fs = text(k, "fstype");
            let label = text(k, "label");
            let partlabel = text(k, "partlabel");
            let own_mp = text(k, "mountpoint");
            let child_mp = k
                .get("children")
                .and_then(|x| x.as_array())
                .and_then(|cs| cs.iter().find_map(|c| Some(text(c, "mountpoint")).filter(|s| !s.is_empty())))
                .unwrap_or_default();
            // The cache partitions carry no filesystem of their own; lsblk just
            // repeats the dm device and mount point under them, so ignore that here.
            let mount = if role == "cache" {
                String::new()
            } else if !own_mp.is_empty() {
                own_mp
            } else {
                child_mp
            };

            let cached_vol = vols.iter().find(|v| part_dev(&v.origin_partuuid) == pname);
            let mut volume = String::new();
            let mut used_bytes = 0u64;
            let mut free_bytes = 0u64;
            let (prole, detail): (&str, String) = if let Some(vol) = cached_vol {
                volume = vol.id.to_string();
                let through_cache = mount_info(&mount).map(|(src, _)| src.contains(vol.dm_name)).unwrap_or(false);
                let d = if mount.is_empty() {
                    format!("Cached as \u{201c}{}\u{201d} \u{00b7} cache is not active right now", vol.id)
                } else if through_cache {
                    format!("Cached as \u{201c}{}\u{201d}", vol.id)
                } else {
                    format!("Cached as \u{201c}{}\u{201d} \u{00b7} mounted directly, cache inactive", vol.id)
                };
                ("cached", d)
            } else if role == "cache" {
                if let Some(vid) = partlabel
                    .strip_prefix("tcache-meta-")
                    .or_else(|| partlabel.strip_prefix("optane-meta-"))
                {
                    ("cache-meta", format!("Cache metadata for \u{201c}{vid}\u{201d}"))
                } else if let Some(vid) = partlabel
                    .strip_prefix("tcache-data-")
                    .or_else(|| partlabel.strip_prefix("optane-cache-"))
                {
                    ("cache-data", format!("Cache data slice for \u{201c}{vid}\u{201d}"))
                } else {
                    ("other", "Cache partition".to_string())
                }
            } else if role == "system" {
                if mount.is_empty() {
                    ("system", "System disk".to_string())
                } else {
                    ("system", format!("System \u{00b7} mounted at {mount}"))
                }
            } else if fs.is_empty() {
                ("empty", "No filesystem".to_string())
            } else if matches!(fs.as_str(), "swap" | "LVM2_member" | "crypto_LUKS" | "linux_raid_member") {
                ("other", format!("{fs} \u{2014} not a regular filesystem"))
            } else if mount.is_empty() {
                ("data", "Not mounted \u{2014} can be added to the cache".to_string())
            } else {
                ("data", format!("Mounted at {mount}"))
            };

            if prole != "cache-meta" && prole != "cache-data" {
                if !mount.is_empty() {
                    let (used, total) = fs_usage(&mount);
                    if total > 0 {
                        used_bytes = used;
                        free_bytes = total.saturating_sub(used);
                    }
                } else if fs.starts_with("ext") {
                    let (used, free) = ext_free_bytes(&pname);
                    used_bytes = used;
                    free_bytes = free;
                }
            }

            partitions.push(PartInfo {
                dev: pname.clone(),
                path: format!("/dev/{pname}"),
                size_bytes: psize,
                fs,
                label,
                mount,
                used_bytes,
                free_bytes,
                role: prole.to_string(),
                volume,
                detail,
            });
        }
        partitions.sort_by(|a, b| a.dev.cmp(&b.dev));

        disks.push(DiskInfo {
            dev: name.clone(),
            path: format!("/dev/{name}"),
            model: {
                let m = text(b, "model");
                if m.is_empty() { "Disk".to_string() } else { m }
            },
            serial: text(b, "serial"),
            size_bytes,
            kind: kind.to_string(),
            role: role.to_string(),
            transport,
            temperature_c,
            reallocated_sectors: counters[0],
            pending_sectors: counters[1],
            uncorrectable_sectors: counters[2],
            media_errors: counters[3],
            health,
            health_detail,
            power_on_hours,
            partitions,
        });
    }

    let rank = |r: &str| match r {
        "cache" => 0,
        "data" => 1,
        _ => 2,
    };
    disks.sort_by(|a, b| rank(&a.role).cmp(&rank(&b.role)).then(a.dev.cmp(&b.dev)));
    DiskReport { disks, cache_free_bytes: gap_sectors * 512 }
}

// ---------------------------------------------------------------- mount blockers

/// Names of containers of one runtime (docker or podman) that bind-mount anything
/// from inside `mount`.
fn container_blockers_using(exe: &str, mount: &str) -> Vec<String> {
    let Ok(out) = run(exe, &["ps", "-q"]) else { return Vec::new() };
    let ids: Vec<&str> = out.split_whitespace().collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let mut args: Vec<&str> = vec!["inspect", "--format", "{{.Name}}|{{range .Mounts}}{{.Source}} {{end}}"];
    args.extend(ids.iter());
    let Ok(info) = run(exe, &args) else { return Vec::new() };
    let prefix = format!("{mount}/");
    let mut names: Vec<String> = Vec::new();
    for line in info.lines() {
        let Some((name, mounts)) = line.split_once('|') else { continue };
        if mounts.split_whitespace().any(|m| m == mount || m.starts_with(&prefix)) {
            let clean = name.trim().trim_start_matches('/').to_string();
            if !clean.is_empty() && !names.contains(&clean) {
                names.push(clean);
            }
        }
    }
    names
}

fn docker_blockers(mount: &str) -> Vec<String> {
    container_blockers_using("/usr/bin/docker", mount)
}

fn podman_blockers(mount: &str) -> Vec<String> {
    container_blockers_using("/usr/bin/podman", mount)
}

/// `runtime stop -t 10 <names>`; Ok when there was nothing to stop.
fn stop_containers_using(exe: &str, runtime: &str, names: &[String]) -> Result<(), String> {
    if names.is_empty() {
        return Ok(());
    }
    let mut args: Vec<&str> = vec!["stop", "-t", "10"];
    args.extend(names.iter().map(|s| s.as_str()));
    run(exe, &args).map(|_| ()).map_err(|e| format!("could not stop the {} containers: {}", runtime, first_line(&e)))
}

/// Stop Docker and Podman containers holding `mount`.
fn stop_container_blockers(mount: &str) -> Result<(Vec<String>, Vec<String>), String> {
    let dockers = docker_blockers(mount);
    stop_containers_using("/usr/bin/docker", "Docker", &dockers)?;
    let podmen = podman_blockers(mount);
    stop_containers_using("/usr/bin/podman", "Podman", &podmen)?;
    Ok((dockers, podmen))
}

fn stopped_note(dockers: &[String], podmen: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    if !dockers.is_empty() {
        parts.push(format!("Docker containers: {}", dockers.join(", ")));
    }
    if !podmen.is_empty() {
        parts.push(format!("Podman containers: {}", podmen.join(", ")));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" Stopped {}.", parts.join("; "))
    }
}

/// Processes with their working directory or an open file under `mount`:
/// (total count, up to four "comm (pid)" labels).
fn process_blockers(mount: &str) -> (usize, Vec<String>) {
    let prefix = format!("{mount}/");
    let under = |p: &str| p == mount || p.starts_with(&prefix);
    let me = std::process::id();
    let mut total = 0usize;
    let mut labels: Vec<String> = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else { return (0, labels) };
    for e in entries.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
        if pid == me {
            continue;
        }
        let dir = e.path();
        let mut holds = fs::read_link(dir.join("cwd")).ok().is_some_and(|p| under(&p.to_string_lossy()));
        if !holds {
            if let Ok(fds) = fs::read_dir(dir.join("fd")) {
                holds = fds.flatten().any(|fd| fs::read_link(fd.path()).ok().is_some_and(|p| under(&p.to_string_lossy())));
            }
        }
        if !holds {
            continue;
        }
        total += 1;
        if labels.len() < 4 {
            let comm = read_trim(dir.join("comm")).unwrap_or_else(|| "process".to_string());
            labels.push(format!("{comm} ({pid})"));
        }
    }
    (total, labels)
}

/// " Still in use by Docker containers: ...; processes: ..." suffix for unmount
/// failures ("" when nothing could be identified).
fn mount_busy_detail(mount: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    let dockers = docker_blockers(mount);
    if !dockers.is_empty() {
        let mut shown = dockers.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        if dockers.len() > 4 {
            shown.push_str(&format!(" +{} more", dockers.len() - 4));
        }
        parts.push(format!("Docker container{}: {}", if dockers.len() == 1 { "" } else { "s" }, shown));
    }
    let podmen = podman_blockers(mount);
    if !podmen.is_empty() {
        let mut shown = podmen.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
        if podmen.len() > 4 {
            shown.push_str(&format!(" +{} more", podmen.len() - 4));
        }
        parts.push(format!("Podman container{}: {}", if podmen.len() == 1 { "" } else { "s" }, shown));
    }
    let (total, labels) = process_blockers(mount);
    if total > 0 {
        let mut shown = labels.join(", ");
        if total > labels.len() {
            shown.push_str(&format!(" +{} more", total - labels.len()));
        }
        parts.push(format!("{} process{}: {}", total, if total == 1 { "" } else { "es" }, shown));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" Still in use by {}.", parts.join("; "))
    }
}

// ---------------------------------------------------------------- setup sizing

/// Parse the optional comma-separated MiB list for `setup`. Empty means even split.
fn parse_sizes(arg: &str, n: usize) -> Result<Vec<u64>, String> {
    if arg.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut v = Vec::new();
    for part in arg.split(',') {
        let m = part.trim().parse::<u64>().map_err(|_| format!("invalid size '{}' (expected MiB)", part.trim()))?;
        v.push(m);
    }
    if v.len() != n {
        return Err(format!("{} sizes given for {} disks", v.len(), n));
    }
    Ok(v)
}

/// Cache-data sectors per target: an explicit MiB list, or an even split of
/// `pool_sectors` (already net of 128 MiB metadata per target), rounded down to 1 MiB.
fn allocate_data_sectors(pool_sectors: u64, n: usize, sizes_mib: &[u64]) -> Result<Vec<u64>, String> {
    if n == 0 {
        return Err("no target disks".to_string());
    }
    if sizes_mib.is_empty() {
        let per = if pool_sectors > 0 { (pool_sectors / n as u64 / 2048) * 2048 } else { 0 };
        if per < SETUP_MIN_DATA {
            let need = (SETUP_META + SETUP_MIN_DATA) as f64 * 512.0 / 1073741824.0;
            return Err(format!("too small: at least {:.1} GiB is needed per disk (128 MiB metadata + 1 GiB cache data)", need));
        }
        return Ok(vec![per; n]);
    }
    if sizes_mib.len() != n {
        return Err(format!("{} sizes given for {} disks", sizes_mib.len(), n));
    }
    let mut v = Vec::with_capacity(n);
    let mut total = 0u64;
    for (i, &mib) in sizes_mib.iter().enumerate() {
        let sec = mib.saturating_mul(2048);
        if sec < SETUP_MIN_DATA {
            return Err(format!("the cache share for disk {} must be at least 1 GiB", i + 1));
        }
        total = total.saturating_add(sec);
        v.push(sec);
    }
    if total > pool_sectors {
        return Err(format!(
            "requested cache space ({:.2} GiB) exceeds the {:.2} GiB available for cache data after {} x 128 MiB metadata",
            total as f64 * 512.0 / 1073741824.0,
            pool_sectors as f64 * 512.0 / 1073741824.0,
            n
        ));
    }
    Ok(v)
}

// ---------------------------------------------------------------- remove disk

/// Partition number of a kernel partition name ("sda1" -> 1, "nvme1n1p3" -> 3).
fn part_number(part: &str) -> Option<u32> {
    fs::read_to_string(format!("/sys/class/block/{part}/partition")).ok()?.trim().parse().ok()
}

/// (meta partition, data partition) kernel names of a volume, read from its boot unit.
fn volume_cache_parts(spec: &VolSpec) -> Option<(String, String)> {
    let unit = fs::read_to_string(format!("{UNIT_DIR}/{}", spec.service)).ok()?;
    let data = part_dev(&spec.data_partuuid);
    if data.is_empty() {
        return None;
    }
    let disk = parent_disk(&data);
    for token in unit.split_whitespace() {
        let uuid = token.trim_matches('"');
        let Some(uuid) = uuid.strip_prefix("/dev/disk/by-partuuid/") else { continue };
        if uuid == spec.data_partuuid {
            continue;
        }
        let dev = part_dev(uuid);
        if !dev.is_empty() && parent_disk(&dev) == disk && block_bytes(&dev) <= 1024 * 1024 * 1024 {
            return Some((dev, data));
        }
    }
    None
}

/// Detach a volume from the cache: it must not be running through the cache right now.
/// Puts the fstab entry back on the raw HDD, removes the boot unit, deletes the two
/// cache partitions (metadata + cache data) and drops the volume from the registry.
/// The filesystem on the HDD is never touched.
fn remove_disk(id: &str) -> ActionResult {
    let fail = |message: String| ActionResult { ok: false, message };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if run(DMSETUP, &["info", spec.dm_name]).is_ok() {
        return fail(format!(
            "{} is still cached right now. Deactivate the cache first (or switch it off), then remove it. Nothing was changed.",
            spec.id
        ));
    }
    let origin = part_dev(&spec.origin_partuuid);
    if origin.is_empty() {
        return fail(format!("cannot find the hard disk partition of {} (PARTUUID {}). Nothing was changed.", spec.id, spec.origin_partuuid));
    }
    let Some((meta_part, data_part)) = volume_cache_parts(spec) else {
        return fail(format!(
            "could not find the cache metadata and cache data partitions for {} (looked in /etc/systemd/system/{}). Nothing was changed.",
            spec.id, spec.service
        ));
    };
    let disk = parent_disk(&data_part);
    if disk == parent_disk(&origin) {
        return fail("the cache partitions and the hard disk are on the same drive. Nothing was changed.".to_string());
    }
    if parent_disk(&meta_part) != disk {
        return fail("the metadata and cache partitions are not on the same cache drive. Nothing was changed.".to_string());
    }
    let (Some(meta_pno), Some(data_pno)) = (part_number(&meta_part), part_number(&data_part)) else {
        return fail(format!("cannot read the partition numbers of {meta_part} / {data_part}. Nothing was changed."));
    };
    if mount_point_of(&format!("/dev/{data_part}")).is_some() || mount_point_of(&format!("/dev/{meta_part}")).is_some() {
        return fail("a cache partition is mounted. Nothing was changed.".to_string());
    }

    // 1) boot entry points back at the plain hard disk; unit is disabled and removed
    if let Err(e) = fstab_set_mount(spec, false) {
        return fail(format!("could not update /etc/fstab: {e}. Nothing was changed."));
    }
    let _ = run(SYSTEMCTL, &["disable", spec.service]);
    let unit_path = format!("{UNIT_DIR}/{}", spec.service);
    if let Err(e) = fs::remove_file(&unit_path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return fail(format!("could not remove {unit_path}: {e}"));
        }
    }
    let _ = run(SYSTEMCTL, &["daemon-reload"]);

    // 2) delete the two cache partitions from the partition table (sfdisk updates
    // GPT and the kernel at once, also on a disk whose other partitions are in use)
    let dev = format!("/dev/{disk}");
    let data_arg = data_pno.to_string();
    let meta_arg = meta_pno.to_string();
    if let Err(e) = run(SFDISK, &["--force", "--delete", &dev, &data_arg, &meta_arg]) {
        return fail(format!(
            "{} was switched back to the plain disk, but the cache partitions could not be deleted: {}. Remove /dev/{data_part} and /dev/{meta_part} manually.",
            spec.id,
            first_line(&e)
        ));
    }
    let _ = run("/usr/bin/udevadm", &["settle"]);

    // 3) drop it from the registry
    let remaining: Vec<VolSpec> = all.iter().filter(|v| v.id != spec.id).cloned().collect();
    if let Err(e) = save_volumes(&remaining) {
        return fail(format!("partitions were freed and the unit removed, but the registry could not be saved: {e}"));
    }
    ActionResult {
        ok: true,
        message: format!(
            "{} removed from the cache: /dev/{} is back on the plain hard disk, its cache slices (/dev/{} and /dev/{}) were freed, and the files on the disk were not touched.",
            spec.id, origin, meta_part, data_part
        ),
    }
}

/// Last SMART self-test state of an ATA disk: (status, detail, "/dev/sdX").
/// None for drives that do not expose the ATA self-test log (e.g. NVMe).
fn smart_test_info(disk: &str) -> Option<(String, String, String)> {
    let out = run_any(SMARTCTL, &["-j", "-a", &format!("/dev/{disk}")])?;
    let v: serde_json::Value = serde_json::from_str(&out).ok()?;
    let st = v.pointer("/ata_smart_data/self_test/status")?;
    let value = st.get("value").and_then(|x| x.as_u64()).unwrap_or(0);
    let string = st.get("string").and_then(|x| x.as_str()).unwrap_or("").to_string();
    let dev = format!("/dev/{disk}");
    if value == 15 || string.to_lowercase().contains("in progress") {
        let polling = v.pointer("/ata_smart_data/self_test/polling_minutes/extended").and_then(|x| x.as_u64()).unwrap_or(0);
        let detail = if polling > 0 {
            format!("Long self-test running: {} (about {} min in total; the drive stays usable)", string, polling)
        } else {
            format!("Self-test running: {string}")
        };
        return Some(("run".to_string(), detail, dev));
    }
    match v.pointer("/ata_smart_self_test_log/standard/table/0") {
        Some(t) => {
            let kind = t.pointer("/type/string").and_then(|x| x.as_str()).unwrap_or("Self-test");
            let status = t.pointer("/status/string").and_then(|x| x.as_str()).unwrap_or("unknown");
            let passed = t.pointer("/status/passed").and_then(|x| x.as_bool());
            let hours = t.get("lifetime_hours").and_then(|x| x.as_u64());
            let lba = t.get("lba").and_then(|x| x.as_u64()).filter(|l| *l > 0);
            let mut detail = format!("Last test: {} \u{2014} {}", kind, status);
            if let Some(h) = hours {
                detail.push_str(&format!(" at {} h power-on", h));
            }
            if let Some(l) = lba {
                detail.push_str(&format!(", first error LBA {}", l));
            }
            let low = status.to_lowercase();
            let st = if passed == Some(true) || low.contains("without error") {
                "ok"
            } else if low.contains("fail") || low.contains("error") {
                "fail"
            } else {
                "warn"
            };
            Some((st.to_string(), detail, dev))
        }
        None => Some(("warn".to_string(), "No SMART self-test recorded yet".to_string(), dev)),
    }
}

/// Start a SMART long self-test on a whole disk; the result shows up in `check`.
fn smart_test(disk_arg: &str) -> ActionResult {
    let fail = |m: String| ActionResult { ok: false, message: m };
    let disk = disk_arg.trim().trim_start_matches("/dev/");
    if disk.is_empty() || !disk.chars().all(|c| c.is_ascii_alphanumeric()) {
        return fail(format!("invalid disk '{disk_arg}'"));
    }
    let report = collect_disks();
    let Some(d) = report.disks.iter().find(|d| d.dev == disk) else {
        return fail(format!("/dev/{disk} is not a whole disk this app knows about"));
    };
    if d.transport != "sata" {
        return fail(format!("/dev/{disk} ({}) does not support ATA SMART self-tests here", d.model));
    }
    match run(SMARTCTL, &["-t", "long", &format!("/dev/{disk}")]) {
        Ok(out) => {
            let line = out
                .lines()
                .find(|l| l.to_lowercase().contains("self-test") || l.to_lowercase().contains("testing"))
                .unwrap_or("Long self-test started")
                .trim()
                .trim_start_matches("== ")
                .trim_end_matches(" ==")
                .to_string();
            ActionResult {
                ok: true,
                message: format!(
                    "{}: {}. A 2 TB drive usually takes 3\u{2013}4 hours; the drive stays usable meanwhile and progress shows on the Health page.",
                    d.model, line
                ),
            }
        }
        Err(e) => fail(format!("could not start the long self-test on /dev/{disk}: {}", first_line(&e))),
    }
}

// ---------------------------------------------------------------- unit dependency check

/// Decode systemd's device escaping for partuuid device units: (valid uuids, malformed tokens).
/// `dev-disk-by\x2dpartuuid-<uuid>.device` is the only valid form; a missing hyphen after
/// `partuuid` (e.g. `dev-disk-by\x2dpartuuid1111...`) never resolves and is reported as bad.
fn unit_device_deps(unit: &str) -> (Vec<String>, Vec<String>) {
    let mut good: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for line in unit.lines() {
        let line = line.trim();
        let rest = if let Some(r) = line.strip_prefix("Requires=") {
            r
        } else if let Some(r) = line.strip_prefix("After=") {
            r
        } else {
            continue;
        };
        for tok in rest.split_whitespace() {
            if !tok.starts_with("dev-disk-by") {
                continue;
            }
            let unescaped = tok.replace("\\x2d", "-");
            if let Some(r) = unescaped.strip_prefix("dev-disk-by-partuuid-") {
                if let Some(uuid) = r.strip_suffix(".device") {
                    if uuid.len() == 36 && uuid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                        let u = uuid.to_string();
                        if !good.contains(&u) {
                            good.push(u);
                        }
                        continue;
                    }
                }
            }
            if !bad.contains(&tok.to_string()) {
                bad.push(tok.to_string());
            }
        }
    }
    (good, bad)
}

/// Partuuid paths referenced from ExecStart lines (`/dev/disk/by-partuuid/<uuid>`).
fn unit_exec_partuuids(unit: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in unit.lines() {
        if !line.trim_start().starts_with("ExecStart=") {
            continue;
        }
        for tok in line.split_whitespace() {
            let tok = tok.trim_matches('"');
            if let Some(u) = tok.strip_prefix("/dev/disk/by-partuuid/") {
                if u.len() == 36 && u.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && !out.contains(&u.to_string()) {
                    out.push(u.to_string());
                }
            }
        }
    }
    out
}

/// Stop Docker/Podman containers holding the volume's mount, then run `activate`.
/// Refuses (without unmounting) if other processes still hold files under the mount.
fn stop_blockers_activate(id: &str) -> ActionResult {
    let fail = |m: String| ActionResult { ok: false, message: m };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    let dm_live = run(DMSETUP, &["info", spec.dm_name]).is_ok();
    let through_cache = mount_info(spec.mount).map(|(s, _)| s == format!("/dev/mapper/{}", spec.dm_name)).unwrap_or(false);
    if dm_live && through_cache {
        return ActionResult { ok: true, message: format!("{} is already cached and active.", spec.id) };
    }
    let (dockers, podmen) = match stop_container_blockers(spec.mount) {
        Ok(v) => v,
        Err(e) => return fail(format!("{} holding {}. Nothing was changed.", e, spec.mount)),
    };
    let note = stopped_note(&dockers, &podmen);
    let (procs, labels) = process_blockers(spec.mount);
    if procs > 0 {
        let mut shown = labels.join(", ");
        if procs > labels.len() {
            shown.push_str(&format!(" +{} more", procs - labels.len()));
        }
        return fail(format!(
            "{} is still in use by {} process{} after stopping containers: {}. Close them and try again.{}",
            spec.mount,
            procs,
            if procs == 1 { "" } else { "es" },
            shown,
            note
        ));
    }
    let mut res = activate(id);
    if res.ok && !note.is_empty() {
        res.message = format!("{}{}", note.trim(), format!(" {}", res.message));
    }
    res
}

/// Stop Docker/Podman containers holding the volume's mount, then run `deactivate`.
fn stop_blockers_deactivate(id: &str) -> ActionResult {
    let fail = |m: String| ActionResult { ok: false, message: m };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if run(DMSETUP, &["info", spec.dm_name]).is_err() {
        return fail(format!("{} has no active cache right now, so there is nothing to deactivate.", spec.id));
    }
    let (dockers, podmen) = match stop_container_blockers(spec.mount) {
        Ok(v) => v,
        Err(e) => return fail(format!("{} holding {}. Nothing was changed.", e, spec.mount)),
    };
    let note = stopped_note(&dockers, &podmen);
    let (procs, labels) = process_blockers(spec.mount);
    if procs > 0 {
        let mut shown = labels.join(", ");
        if procs > labels.len() {
            shown.push_str(&format!(" +{} more", procs - labels.len()));
        }
        return fail(format!(
            "{} is still in use by {} process{} after stopping containers: {}. Close them and try again; the cache is still active.{}",
            spec.mount,
            procs,
            if procs == 1 { "" } else { "es" },
            shown,
            note
        ));
    }
    let mut res = deactivate(id);
    if res.ok && !note.is_empty() {
        res.message = format!("{}{}", note.trim(), format!(" {}", res.message));
    }
    res
}

/// Stop Docker/Podman containers holding the volume's mount, then run `unmount_volume`.
fn stop_blockers_unmount(id: &str) -> ActionResult {
    let fail = |m: String| ActionResult { ok: false, message: m };
    let all = load_volumes();
    let Some(spec) = all.iter().find(|v| v.id == id) else {
        return fail(format!("unknown volume '{id}'"));
    };
    if mount_info(spec.mount).is_none() {
        return fail(format!("{} is not mounted at {}.", spec.id, spec.mount));
    }
    let (dockers, podmen) = match stop_container_blockers(spec.mount) {
        Ok(v) => v,
        Err(e) => return fail(format!("{} holding {}. Nothing was changed.", e, spec.mount)),
    };
    let note = stopped_note(&dockers, &podmen);
    let (procs, labels) = process_blockers(spec.mount);
    if procs > 0 {
        let mut shown = labels.join(", ");
        if procs > labels.len() {
            shown.push_str(&format!(" +{} more", procs - labels.len()));
        }
        return fail(format!(
            "{} is still in use by {} process{} after stopping containers: {}. Close them and try again; {} is still mounted.{}",
            spec.mount,
            procs,
            if procs == 1 { "" } else { "es" },
            shown,
            spec.mount,
            note
        ));
    }
    let mut res = unmount_volume(id);
    if res.ok && !note.is_empty() {
        res.message = format!("{}{}", note.trim(), format!(" {}", res.message));
    }
    res
}

// ---------------------------------------------------------------- health checks

fn fstab_source_for(mount: &str) -> Option<String> {
    let content = fs::read_to_string("/etc/fstab").ok()?;
    for line in content.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if !line.trim_start().starts_with('#') && fields.get(1) == Some(&mount) {
            return Some(fields[0].to_string());
        }
    }
    None
}

/// "Check everything" for the Health page: app install, cache drive, SMART and per-volume
/// boot/mount consistency. Read-only.
fn collect_check() -> CheckReport {
    let mut items: Vec<CheckItem> = Vec::new();
    fn push(items: &mut Vec<CheckItem>, name: &str, status: &str, detail: String) {
        items.push(CheckItem { name: name.to_string(), status: status.to_string(), detail, device: String::new() });
    }

    if Path::new(HELPER_PATH).exists() {
        push(&mut items, "Helper installed", "ok", format!("{HELPER_PATH}"));
    } else {
        push(&mut items, "Helper installed", "fail", format!("{HELPER_PATH} is missing and the app cannot read or change anything"));
    }
    if Path::new(SUDOERS_FILE).exists() {
        push(&mut items, "Passwordless helper access", "ok", format!("{SUDOERS_FILE} present"));
    } else {
        push(&mut items, "Passwordless helper access", "warn", format!("{SUDOERS_FILE} is missing: actions will ask for a password"));
    }
    if Path::new(UDEV_RULE).exists() || Path::new(LEGACY_UDEV_RULE).exists() {
        push(&mut items, "Automounter rule", "ok", "Raw cache partitions are hidden from desktop automounters".to_string());
    } else {
        push(&mut items, "Automounter rule", "warn", format!("{UDEV_RULE} is missing: an automounter could try to mount raw partitions"));
    }

    let cache_drive = find_cache_disk();
    match &cache_drive {
        Some((_, disk, model)) => {
            let (gap, _, _) = cache_free_sectors();
            let free = if gap > 0 { format!("{} free for new cache slices", fmt_mib(gap * 512)) } else { "fully assigned, no free space for new slices".to_string() };
            push(&mut items, "Cache drive", "ok", format!("{} (/dev/{}) \u{2014} {}", model.trim(), disk, free));
        }
        None => push(&mut items, "Cache drive", "fail", "No cache drive found".to_string()),
    }

    let disks = collect_disks();
    for d in disks.disks.iter() {
        let issues: Vec<&str> = d.health_detail.split(" \u{00b7} ").filter(|p| p.contains("sectors") || p.contains("media errors")).collect();
        let name = format!("SMART: {}", d.model);
        if d.health == "failed" {
            push(&mut items, &name, "fail", format!("{} \u{2014} SMART reports failure", d.path));
        } else if !issues.is_empty() {
            push(&mut items, &name, "warn", format!("{} \u{2014} {}", d.path, issues.join(" \u{00b7} ")));
        } else if d.health == "passed" {
            push(&mut items, &name, "ok", format!("{} \u{2014} SMART passed", d.path));
        } else {
            push(&mut items, &name, "warn", format!("{} \u{2014} SMART data not available", d.path));
        }
        if let Some((st, detail, dev)) = smart_test_info(&d.dev) {
            items.push(CheckItem { name: format!("SMART test: {}", d.model), status: st, detail, device: dev });
        }
    }

    let vols = load_volumes();
    for spec in vols.iter() {
        let label = format!("Volume \u{201c}{}\u{201d}", spec.id);
        match volume_cache_parts(spec) {
            Some((meta, data)) => push(&mut items, 
                &format!("{label}: cache slices"),
                "ok",
                format!("128 MiB metadata (/dev/{meta}) + {} cache data (/dev/{data})", fmt_mib(block_bytes(&data))),
            ),
            None => push(&mut items, 
                &format!("{label}: cache slices"),
                "fail",
                "Cache metadata / cache data partitions not found for this volume".to_string(),
            ),
        }
        let unit_path = format!("{UNIT_DIR}/{}", spec.service);
        let unit_exists = Path::new(&unit_path).exists();
        let enabled = service_enabled(spec);
        match (unit_exists, enabled) {
            (true, true) => push(&mut items, &format!("{label}: boot service"), "ok", format!("{} exists and is enabled", spec.service)),
            (true, false) => push(&mut items, &format!("{label}: boot service"), "warn", format!("{} is disabled (cache deactivated)", spec.service)),
            (false, _) => push(&mut items, &format!("{label}: boot service"), "fail", format!("{unit_path} is missing")),
        }
        if unit_exists {
            if let Ok(unit_text) = fs::read_to_string(&unit_path) {
                let (uuids, bad) = unit_device_deps(&unit_text);
                let exec_uuids = unit_exec_partuuids(&unit_text);
                let missing: Vec<&str> = uuids.iter().filter(|u| !Path::new(&format!("/dev/disk/by-partuuid/{u}")).exists()).map(|s| s.as_str()).collect();
                let missing_exec: Vec<&str> = exec_uuids.iter().filter(|u| !Path::new(&format!("/dev/disk/by-partuuid/{u}")).exists()).map(|s| s.as_str()).collect();
                let item = format!("{label}: boot unit devices");
                if !bad.is_empty() {
                    push(&mut items, &item, "fail", format!("Unit lists a device name systemd cannot resolve: {} (missing hyphen after partuuid?)", bad.join(", ")));
                } else if !missing.is_empty() {
                    push(&mut items, &item, "fail", format!("Unit waits for missing partition(s): /dev/disk/by-partuuid/{}", missing.join(", ")));
                } else if !missing_exec.is_empty() {
                    push(&mut items, &item, "fail", format!("ExecStart points at missing partition(s): /dev/disk/by-partuuid/{}", missing_exec.join(", ")));
                } else {
                    push(&mut items, &item, "ok", format!("{} device dependencies and {} ExecStart partition(s) exist", uuids.len(), exec_uuids.len()));
                }
            }
        }
        let dm_name = spec.dm_name.to_string();
        match fstab_source_for(spec.mount) {
            Some(src) if src == format!("/dev/mapper/{dm_name}") => {
                if enabled {
                    push(&mut items, &format!("{label}: fstab"), "ok", format!("{} mounts through /dev/mapper/{dm_name}", spec.mount));
                } else {
                    push(&mut items, &format!("{label}: fstab"), "warn", format!("{} is set to mount through the cache while the boot service is disabled", spec.mount));
                }
            }
            Some(src) if src.starts_with("PARTUUID=") => {
                if enabled {
                    push(&mut items, &format!("{label}: fstab"), "warn", format!("{} points at the plain disk while the boot service is enabled", spec.mount));
                } else {
                    push(&mut items, &format!("{label}: fstab"), "ok", format!("{} points at the plain disk (cache deactivated)", spec.mount));
                }
            }
            Some(src) => push(&mut items, &format!("{label}: fstab"), "warn", format!("unexpected fstab source for {}: {src}", spec.mount)),
            None => push(&mut items, &format!("{label}: fstab"), "fail", format!("no /etc/fstab entry for {}", spec.mount)),
        }
        let dm_live = run(DMSETUP, &["info", &dm_name]).is_ok();
        let through_cache = mount_info(spec.mount).map(|(s, _)| s == format!("/dev/mapper/{dm_name}")).unwrap_or(false);
        if dm_live && through_cache {
            push(&mut items, &format!("{label}: mount"), "ok", format!("Active through the cache at {}", spec.mount));
        } else if !dm_live && !enabled {
            push(&mut items, &format!("{label}: mount"), "ok", format!("Cache deactivated; {} is used directly", spec.mount));
        } else if dm_live && !through_cache {
            push(&mut items, &format!("{label}: mount"), "warn", format!("{} is not mounted at {}", dm_name, spec.mount));
        } else {
            push(&mut items, 
                &format!("{label}: mount"),
                "warn",
                format!("Not running in this boot (nothing uses {} right now); a reboot or Activate starts it", spec.mount),
            );
        }
    }

    let ok = items.iter().filter(|i| i.status == "ok").count();
    let warn = items.iter().filter(|i| i.status == "warn").count();
    let fail = items.iter().filter(|i| i.status == "fail").count();
    CheckReport { items, ok, warn, fail }
}

fn fmt_mib(bytes: u64) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.2} GiB", mib / 1024.0)
    } else if mib >= 10.0 {
        format!("{mib:.0} MiB")
    } else {
        format!("{mib:.1} MiB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_split_uses_pool_and_rounds_to_mib() {
        // 2 targets, pool = 10 GiB + 1.5 MiB -> each gets 5 GiB, remainder dropped.
        let pool = 10 * 1024 * 2048 + 3 * 1024;
        let out = allocate_data_sectors(pool, 2, &[]).unwrap();
        assert_eq!(out, vec![(5 * 1024) * 2048, (5 * 1024) * 2048]);
    }

    #[test]
    fn even_split_rejects_too_small_pool() {
        let pool = (2 * 1024 - 1) * 2048; // just under 1 GiB per disk for 2 disks
        let err = allocate_data_sectors(pool, 2, &[]).unwrap_err();
        assert!(err.contains("too small"), "{err}");
    }

    #[test]
    fn explicit_sizes_are_used_verbatim() {
        let out = allocate_data_sectors(20 * 1024 * 2048, 2, &[4096, 6144]).unwrap();
        assert_eq!(out, vec![4096 * 2048, 6144 * 2048]);
    }

    #[test]
    fn explicit_sizes_enforce_minimum_and_pool() {
        assert!(allocate_data_sectors(20 * 1024 * 2048, 2, &[512, 4096]).unwrap_err().contains("at least 1 GiB"));
        assert!(allocate_data_sectors(6 * 1024 * 2048, 2, &[4096, 4096]).unwrap_err().contains("exceeds"));
        assert!(allocate_data_sectors(20 * 1024 * 2048, 2, &[4096]).unwrap_err().contains("1 sizes given for 2 disks"));
    }

    #[test]
    fn parse_sizes_accepts_empty_and_rejects_garbage() {
        assert_eq!(parse_sizes("", 3).unwrap(), Vec::<u64>::new());
        assert_eq!(parse_sizes(" 1024, 2048 ", 2).unwrap(), vec![1024, 2048]);
        assert!(parse_sizes("1024,abc", 2).unwrap_err().contains("invalid size"));
        assert!(parse_sizes("1024", 2).unwrap_err().contains("1 sizes given for 2 disks"));
    }

    #[test]
    fn dm_status_line_is_parsed() {
        let line = "0 1953521664 cache 8 160/32768 128 48977/49760 602290 36412 33558 190 0 0 0 3 metadata2 writeback no_discard_passdown 2 migration_threshold 2048 smq 0 rw -";
        let p = parse_dm_status(line).unwrap();
        assert_eq!(p.block_size_sectors, 128);
        assert_eq!(p.mode, "writeback");
        assert_eq!(p.policy, "smq");
        assert_eq!((p.cache_used, p.cache_total), (48977, 49760));
        assert_eq!((p.read_hits, p.read_misses, p.write_hits, p.write_misses, p.dirty), (602290, 36412, 33558, 190, 0));
        assert!(parse_dm_status("0 1 linear").is_none());
        assert_eq!(parse_pair("123/456"), Some((123, 456)));
        assert_eq!(parse_pair("nope"), None);
    }

    #[test]
    fn helper_text_parsers() {
        assert_eq!(first_line("device-mapper: reload ioctl failed: Invalid argument\nmore"), "reload ioctl failed: Invalid argument");
        assert_eq!(slugify("My Disk 1"), "my-disk-1");
    }

    #[test]
    fn unit_deps_parse_good_and_flag_missing_hyphen() {
        let unit = "[Unit]\nRequires=dev-disk-by\\x2dpartuuid-11111111-1111-1111-1111-111111111111.device dev-disk-by\\x2dpartuuid11111111-1111-1111-1111-111111111111.device\nAfter=dev-disk-by\\x2dpartuuid-22222222-2222-2222-2222-222222222222.device\n";
        let (good, bad) = unit_device_deps(unit);
        assert_eq!(good.len(), 2);
        assert_eq!(bad.len(), 1);
        assert!(bad[0].contains("partuuid11111111"));
    }

    #[test]
    fn unit_exec_partuuids_are_collected() {
        let unit = "ExecStart=/usr/bin/dmsetup create x --table \"0 1 cache /dev/disk/by-partuuid/11111111-1111-1111-1111-111111111111 /dev/disk/by-partuuid/22222222-2222-2222-2222-222222222222 /dev/disk/by-partuuid/33333333-3333-3333-3333-333333333333 128 2 writeback\"\n";
        let out = unit_exec_partuuids(unit);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], "11111111-1111-1111-1111-111111111111");
    }

    #[test]
    fn mount_busy_detail_is_empty_for_unused_path() {
        assert_eq!(mount_busy_detail("/tmp/tcache-no-such-mount-xyz"), "".to_string());
    }
}
