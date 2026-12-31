#!/usr/bin/env bash
# Boot a throwaway Debian cloud VM with an empty 4 GiB "SSD" (/dev/nvme0n1) and a 1 GiB
# "HDD" (/dev/vdc) and exercise the helper paths that cannot be tested on the host:
#   first setup (partition + units + fstab + registry + mount through dm-cache),
#   write + read, deactivate, activate, reboot, then remove-disk.
# Everything happens inside the VM; the host disks/config are never touched.
#
# Needs: qemu-base (qemu-system-x86_64, qemu-img), mtools, mkfs.vfat (dosfstools),
#        curl, KVM (/dev/kvm). Run from the project folder:  ./vm-test.sh
# Env: VM_DIR (default /tmp/tcache-vm), HELPER_BIN, TIMEOUT (seconds, default 420).
set -euo pipefail
cd "$(dirname "$0")"

VM_DIR=${VM_DIR:-/tmp/tcache-vm}
HELPER_BIN=${HELPER_BIN:-target/release/tcache-helper}
TIMEOUT=${TIMEOUT:-420}
IMG_URL="https://cloud.debian.org/images/cloud/trixie/latest/debian-13-genericcloud-amd64.qcow2"
mkdir -p "$VM_DIR"

if [ ! -x "$HELPER_BIN" ]; then
    echo "Helper binary not found at $HELPER_BIN (build it or set HELPER_BIN)" >&2
    exit 2
fi
for t in qemu-system-x86_64 qemu-img mcopy mkfs.vfat curl; do
    command -v "$t" >/dev/null || { echo "Missing tool: $t" >&2; exit 2; }
done
[ -e /dev/kvm ] || { echo "Missing /dev/kvm" >&2; exit 2; }

if [ ! -f "$VM_DIR/debian.qcow2" ]; then
    echo "Downloading Debian 13 genericcloud image (~326 MiB)..."
    curl -sL -o "$VM_DIR/debian.qcow2.part" "$IMG_URL"
    mv "$VM_DIR/debian.qcow2.part" "$VM_DIR/debian.qcow2"
fi

rm -f "$VM_DIR/root.qcow2" "$VM_DIR/ssd.qcow2" "$VM_DIR/hdd.qcow2" "$VM_DIR/seed.img" "$VM_DIR/serial.log"
qemu-img create -q -f qcow2 -F qcow2 -b "$VM_DIR/debian.qcow2" "$VM_DIR/root.qcow2"
qemu-img create -q -f qcow2 "$VM_DIR/ssd.qcow2" 4G
qemu-img create -q -f qcow2 "$VM_DIR/hdd.qcow2" 1G

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

cat > "$WORK/stage1.sh" <<'EOS1'
#!/bin/bash
exec > /dev/ttyS0 2>&1
LOG=/dev/ttyS0
say() { echo "$@"; }
say "=== STAGE1 start ==="
export DEBIAN_FRONTEND=noninteractive
# The helper calls tools by their Arch paths (/usr/bin); Debian keeps some in /usr/sbin.
for c in dmsetup blkid sfdisk modprobe tune2fs smartctl; do
    [ -e /usr/bin/$c ] || { [ -x /usr/sbin/$c ] && ln -s /usr/sbin/$c /usr/bin/$c; }
done
missing=""
for c in dmsetup sfdisk blkid mkfs.ext4 tune2fs modprobe lsblk; do
    command -v "$c" >/dev/null || missing="$missing $c"
done
if [ -n "$missing" ]; then
    say "installing tools for:$missing"
    apt-get update -qq && apt-get install -y -qq dmsetup util-linux e2fsprogs kmod >/dev/null
fi
say "modprobe dm_cache: $(modprobe dm_cache dm_cache_smq 2>&1 || echo FAILED)"
[ -d /sys/module/dm_cache ] && say "dm_cache module loaded" || say "dm_cache module MISSING"
say "--- prepare /dev/vdc1 (ext4 target disk)"
sfdisk --wipe always --wipe-partitions always /dev/vdc >/dev/null 2>&1 <<'EOF'
label: gpt
type=linux
EOF
sleep 1
[ -b /dev/vdc1 ] || partprobe /dev/vdc
sleep 1
mkfs.ext4 -q -L VMData /dev/vdc1
say "--- setup-candidates"
/usr/local/libexec/tcache-helper setup-candidates > /root/cands.json
python3 - <<'PY' >> "$LOG" 2>&1 || cat /root/cands.json >> "$LOG"
import json
c=json.load(open('/root/cands.json'))
print("cache_disks:", [(d['dev'], d['state'], d['detail']) for d in c['cache_disks']])
print("targets:", [(d['dev'], d['state'], d['detail']) for d in c['targets']])
PY
say "--- setup /dev/nvme0n1 /dev/vdc1 1024"
/usr/local/libexec/tcache-helper setup /dev/nvme0n1 /dev/vdc1 1024 > /root/setup.json
cat /root/setup.json >> "$LOG"
say "--- lsblk vdb"
lsblk -o NAME,SIZE,PARTLABEL,PARTUUID,MOUNTPOINT /dev/nvme0n1 >> "$LOG" 2>&1
say "--- fstab"
grep -E "vmdata" /etc/fstab >> "$LOG" 2>&1 || say "no fstab line"
say "--- unit"
cat /etc/systemd/system/dm-cache-vmdata.service >> "$LOG" 2>&1
say "--- registry"
cat /var/lib/tcache/volumes.json >> "$LOG" 2>&1
say "--- dmsetup / mount / test file"
dmsetup ls >> "$LOG" 2>&1
findmnt /mnt/vmdata -o SOURCE,TARGET,FSTYPE >> "$LOG" 2>&1
echo "hello-through-cache" > /mnt/vmdata/test.txt && cat /mnt/vmdata/test.txt >> "$LOG" 2>&1
say "--- status after setup"
/usr/local/libexec/tcache-helper status >> "$LOG" 2>&1
say "--- deactivate"
/usr/local/libexec/tcache-helper deactivate vmdata >> "$LOG" 2>&1
findmnt /mnt/vmdata -o SOURCE,TARGET >> "$LOG" 2>&1
say "--- activate"
/usr/local/libexec/tcache-helper activate vmdata >> "$LOG" 2>&1
findmnt /mnt/vmdata -o SOURCE,TARGET >> "$LOG" 2>&1
say "--- stage1 done, scheduling stage2 on boot"
cat > /etc/systemd/system/vm-stage2.service <<'EOF'
[Unit]
Description=TCache VM test stage 2
After=multi-user.target local-fs.target
Wants=local-fs.target
[Service]
Type=oneshot
ExecStart=/root/stage2.sh
[Install]
WantedBy=multi-user.target
EOF
cat > /root/stage2.sh <<'EOS2'
#!/bin/bash
exec > /dev/ttyS0 2>&1
LOG=/dev/ttyS0
say() { echo "$@"; }
say "=== STAGE2 boot start ==="
src=""
for i in $(seq 1 30); do
    src=$(findmnt -n -o SOURCE /mnt/vmdata 2>/dev/null || true)
    echo "$src" | grep -q "/dev/mapper/vmdata-cache" && break
    sleep 1
done
say "boot mount source: $src"
findmnt /mnt/vmdata -o SOURCE,TARGET,FSTYPE >> "$LOG" 2>&1
/usr/local/libexec/tcache-helper status >> "$LOG" 2>&1
/usr/local/libexec/tcache-helper check >> "$LOG" 2>&1
echo "after-boot" > /mnt/vmdata/boot.txt 2>>"$LOG" && cat /mnt/vmdata/boot.txt >> "$LOG" 2>&1
say "--- unmount-volume vmdata"
/usr/local/libexec/tcache-helper stop-blockers-unmount vmdata >> "$LOG" 2>&1
if [ -z "$(findmnt -n -o SOURCE /mnt/vmdata 2>/dev/null)" ]; then say "vmdata unmounted ok"; else say "vmdata STILL MOUNTED"; fi
say "--- mount-volume vmdata"
/usr/local/libexec/tcache-helper mount-volume vmdata >> "$LOG" 2>&1
if [ "$(findmnt -n -o SOURCE /mnt/vmdata 2>/dev/null)" = "/dev/mapper/vmdata-cache" ]; then say "vmdata remounted through cache"; else say "vmdata remount FAILED"; fi
cat /mnt/vmdata/boot.txt >> "$LOG" 2>&1 || say "file unreadable after remount"
say "--- deactivate before remove"
/usr/local/libexec/tcache-helper deactivate vmdata >> "$LOG" 2>&1
findmnt /mnt/vmdata -o SOURCE,TARGET >> "$LOG" 2>&1
say "--- remove-disk vmdata"
/usr/local/libexec/tcache-helper remove-disk vmdata >> "$LOG" 2>&1
say "--- after remove"
lsblk -o NAME,SIZE,PARTLABEL,MOUNTPOINT /dev/nvme0n1 >> "$LOG" 2>&1
grep -n "vmdata" /etc/fstab >> "$LOG" 2>&1 || say "no fstab entry"
ls /etc/systemd/system/dm-cache-vmdata.service >> "$LOG" 2>&1 || say "unit removed"
cat /var/lib/tcache/volumes.json >> "$LOG" 2>&1
cat /mnt/vmdata/test.txt >> "$LOG" 2>&1 || say "files still readable"
say "=== STAGE2 done ==="
systemctl poweroff -f
EOS2
chmod +x /root/stage2.sh
systemctl daemon-reload
systemctl enable vm-stage2.service >/dev/null 2>&1
# give serial output a moment to flush, then reboot into stage 2
sync
sleep 1
reboot
EOS1
chmod +x "$WORK/stage1.sh"

cat > "$WORK/meta-data" <<EOF
instance-id: tcache-vm-$(date +%s)
local-hostname: tcache-vm
EOF

{
    cat <<'EOS'
#cloud-config
users:
  - default
ssh_pwauth: false
write_files:
  - path: /usr/local/libexec/tcache-helper
    permissions: '0755'
    encoding: b64
    content: |
EOS
    base64 -w 76 "$HELPER_BIN" | sed 's/^/      /'
    cat <<'EOS'
  - path: /root/stage1.sh
    permissions: '0755'
    content: |
EOS
    sed 's/^/      /' "$WORK/stage1.sh"
    cat <<'EOS'
runcmd:
  - [ bash, /root/stage1.sh ]
EOS
} > "$WORK/user-data"

truncate -s 12M "$WORK/seed.img"
mkfs.vfat -n cidata "$WORK/seed.img" >/dev/null
mcopy -i "$WORK/seed.img" "$WORK/user-data" ::user-data
mcopy -i "$WORK/seed.img" "$WORK/meta-data" ::meta-data
mv "$WORK/seed.img" "$VM_DIR/seed.img"

echo "Booting VM (timeout ${TIMEOUT}s)..."
set +e
timeout "$TIMEOUT" qemu-system-x86_64 \
    -enable-kvm -cpu host -smp 2 -m 2048 \
    -drive "file=$VM_DIR/root.qcow2,if=virtio,format=qcow2" \
    -drive "file=$VM_DIR/seed.img,if=virtio,format=raw,readonly=on" \
    -drive "file=$VM_DIR/hdd.qcow2,if=virtio,format=qcow2" \
    -drive "file=$VM_DIR/ssd.qcow2,if=none,id=ssd,format=qcow2" \
    -device "nvme,drive=ssd,serial=TCVMSSD01" \
    -nic user,model=virtio-net-pci \
    -display none -serial "file:$VM_DIR/serial.log" -monitor none \
    >/dev/null 2>&1
rc=$?
set -e
echo "qemu exit: $rc"

# Pull the result log out of the serial console (stage scripts tee the same lines).
awk '/=== STAGE1 start ===/,/=== STAGE2 done ===/' "$VM_DIR/serial.log" | tr -d '\r' > "$VM_DIR/result.txt" || true

pass=0; fail=0
check() {
    if grep -qF -- "$1" "$VM_DIR/result.txt"; then
        echo "  PASS  $2"; pass=$((pass + 1))
    else
        echo "  FAIL  $2"; fail=$((fail + 1))
    fi
}
echo "Checks:"
check '"ok":true' "setup / deactivate / activate returned ok"
check 'STAGE1 start' "stage 1 ran"
check "dm_cache module loaded" "dm_cache module available in guest kernel"
check "/dev/mapper/vmdata-cache" "volume mounted through dm-cache after setup"
check "hello-through-cache" "wrote and read a file through the cache"
check "STAGE2 boot start" "VM rebooted into stage 2"
check "boot mount source: /dev/mapper/vmdata-cache" "cache came back automatically after reboot"
check "after-boot" "file readable through cache after reboot"
check '"model":"QEMU NVMe Ctrl"' "generic NVMe recognized as cache drive (status)"
check '"name":"Cache drive"' "check reports the cache drive row"
check "vmdata unmounted ok" "unmount-volume unmounted the volume"
check "vmdata remounted through cache" "mount-volume mounted through the cache again"
check "removed from the cache" "remove-disk succeeded"
check "STAGE2 done" "stage 2 finished"
echo
if [ "$fail" -gt 0 ] || [ "$pass" -eq 0 ]; then
    echo "RESULT: FAILED ($pass passed, $fail failed). Logs: $VM_DIR/result.txt, $VM_DIR/serial.log"
    if [ -s "$VM_DIR/result.txt" ]; then tail -60 "$VM_DIR/result.txt"; else echo "(no serial output captured; see $VM_DIR/serial.log)"; fi
    exit 1
fi
echo "RESULT: OK ($pass checks passed). Log: $VM_DIR/result.txt"
