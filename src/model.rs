//! Data exchanged between the root helper (`tcache-helper status`) and the GUI.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Status {
    /// Unix epoch seconds when the helper collected this snapshot.
    pub timestamp: u64,
    #[serde(alias = "optane", rename = "cache_info")]
    pub cache_info: CacheInfo,
    pub volumes: Vec<VolumeStatus>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CacheInfo {
    pub model: String,
    pub firmware: String,
    pub serial: String,
    pub capacity_bytes: u64,
    /// e.g. "8.0 GT/s x2"
    pub link_speed: String,
    pub temperature_c: Option<i64>,
    pub percentage_used: Option<u64>,
    pub power_on_hours: Option<u64>,
    pub data_read_tb: Option<f64>,
    pub data_written_tb: Option<f64>,
    pub media_errors: Option<u64>,
    pub health_ok: bool,
    /// Usable cache capacity of all cache-data partitions together.
    pub cache_data_bytes: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct VolumeStatus {
    pub id: String,
    pub dm_name: String,
    pub mount: String,
    pub assembled: bool,
    pub mounted_through_cache: bool,
    /// Whether the systemd unit that assembles this cache at boot is enabled.
    pub service_enabled: bool,
    pub mode: String,
    pub policy: String,
    pub block_size_kb: u64,
    pub cache_used_blocks: u64,
    pub cache_total_blocks: u64,
    pub cache_used_bytes: u64,
    pub cache_data_bytes: u64,
    pub read_hits: u64,
    pub read_misses: u64,
    pub write_hits: u64,
    pub write_misses: u64,
    pub demotions: u64,
    pub promotions: u64,
    pub dirty_blocks: u64,
    pub dirty_bytes: u64,
    pub origin_dev: String,
    pub origin_model: String,
    pub origin_partuuid: String,
    pub origin_size_bytes: u64,
    pub fs_used_bytes: u64,
    pub fs_total_bytes: u64,
    pub mount_source: String,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}

/// One disk or partition offered by `tcache-helper candidates`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiskItem {
    /// Kernel block device name, e.g. "sdc1".
    pub dev: String,
    /// "/dev/sdc1"
    pub path: String,
    pub model: String,
    pub size_bytes: u64,
    /// Filesystem type reported by blkid ("" when none).
    pub fs: String,
    pub label: String,
    /// Mount point if it is mounted right now ("" otherwise).
    pub mount: String,
    /// "available" | "needs_unmount" | "cached" | "system" | "unsupported"
    pub state: String,
    pub detail: String,
}

/// Answer of `tcache-helper candidates`: everything the Add Disk dialog needs.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiskChoices {
    /// Largest free, 1 MiB aligned gap on the cache drive (bytes) - what a new slice could use.
    #[serde(alias = "optane_free_bytes")]
    pub cache_free_bytes: u64,
    #[serde(alias = "optane_total_bytes")]
    pub cache_total_bytes: u64,
    /// Bytes of the cache drive already assigned to cache-data partitions.
    pub cache_data_bytes: u64,
    pub items: Vec<DiskItem>,
}

/// A whole SSD/NVMe disk offered by `tcache-helper setup-candidates` as a cache drive.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CacheDiskItem {
    /// Kernel block device name of the whole disk, e.g. "nvme1n1" or "sdc".
    pub dev: String,
    pub path: String,
    pub model: String,
    pub size_bytes: u64,
    /// "ready" | "in_use" | "system" | "has_data"
    pub state: String,
    pub detail: String,
    /// Volume ids already cached on this disk.
    pub volumes: Vec<String>,
}

/// Answer of `tcache-helper setup-candidates`: whole SSDs/NVMe drives for the
/// cache role and uncached data partitions that could be accelerated.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct SetupCandidates {
    pub cache_disks: Vec<CacheDiskItem>,
    pub targets: Vec<DiskItem>,
}

/// One physical drive and its partitions, as shown on the Disks page.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiskInfo {
    /// Kernel disk name, e.g. "sda" or "nvme1n1".
    pub dev: String,
    pub path: String,
    pub model: String,
    pub serial: String,
    pub size_bytes: u64,
    /// "NVMe" | "SSD" | "HDD"
    pub kind: String,
    /// "cache" (the cache drive) | "data" | "system"
    pub role: String,
    /// "nvme" | "sata" | "usb" | ""
    pub transport: String,
    pub temperature_c: Option<i64>,
    /// Raw SMART trouble counters (0 when not reported): reallocated (ATA 5), pending
    /// (ATA 197), uncorrectable (ATA 198), NVMe media errors.
    #[serde(default)]
    pub reallocated_sectors: u64,
    #[serde(default)]
    pub pending_sectors: u64,
    #[serde(default)]
    pub uncorrectable_sectors: u64,
    #[serde(default)]
    pub media_errors: u64,
    /// "passed" | "failed" | "unknown"
    pub health: String,
    /// e.g. "SMART passed · 49 °C" is not included; this carries SMART notes only.
    pub health_detail: String,
    pub power_on_hours: Option<u64>,
    pub partitions: Vec<PartInfo>,
}

/// One partition of a `DiskInfo`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct PartInfo {
    pub dev: String,
    pub path: String,
    pub size_bytes: u64,
    /// Filesystem type from blkid ("" when none).
    pub fs: String,
    pub label: String,
    /// Mount point currently in use (through the cache when cached).
    pub mount: String,
    /// Filesystem usage in bytes; 0 when unknown (unmounted and not ext).
    pub used_bytes: u64,
    pub free_bytes: u64,
    /// "cached" | "cache-data" | "cache-meta" | "data" | "system" | "other" | "empty"
    pub role: String,
    /// Volume id when the partition is cached, else "".
    pub volume: String,
    pub detail: String,
}

/// Answer of `tcache-helper disks`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiskReport {
    pub disks: Vec<DiskInfo>,
    /// Largest free gap on the cache drive that a new cache slice could use (bytes).
    #[serde(alias = "optane_free_bytes")]
    pub cache_free_bytes: u64,
}

/// One line of `tcache-helper check`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CheckItem {
    pub name: String,
    /// "ok" | "warn" | "fail" | "run" (self-test in progress)
    pub status: String,
    pub detail: String,
    /// Block device the item offers an action for (e.g. "/dev/sda" for SMART self-test), else "".
    #[serde(default)]
    pub device: String,
}

/// Answer of `tcache-helper check`: health checks over cache, boot setup and drives.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct CheckReport {
    pub items: Vec<CheckItem>,
    pub ok: usize,
    pub warn: usize,
    pub fail: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_disk_reports_accept_legacy_and_new_field_names() {
        for key in ["optane", "cache_info"] {
            let info = r#"{"model":"X","firmware":"","serial":"","capacity_bytes":0,"link_speed":"","health_ok":true,"cache_data_bytes":0}"#;
            let json = format!(r#"{{"timestamp":1,"{key}":{info},"volumes":[]}}"#);
            let s: Status = serde_json::from_str(&json).unwrap();
            assert_eq!(s.cache_info.model, "X");
        }
        let d: DiskReport = serde_json::from_str(r#"{"disks":[],"optane_free_bytes":5}"#).unwrap();
        assert_eq!(d.cache_free_bytes, 5);
        let c: DiskChoices =
            serde_json::from_str(r#"{"optane_free_bytes":3,"optane_total_bytes":9,"cache_data_bytes":0,"items":[]}"#).unwrap();
        assert_eq!((c.cache_free_bytes, c.cache_total_bytes), (3, 9));
    }
}
