#!/usr/bin/env bash
# Check both Optane dm-cache volumes (frossbit is live now, podaci after reboot).
set -u
ok=0
for pair in podaci:/mnt/podaci frossbit:/mnt/frossbit; do
  name=${pair%%:*}
  mnt=${pair#*:}
  dev=/dev/mapper/$name-cache
  echo "== $name  ($dev -> $mnt)"
  printf 'service:  %s / %s\n' "$(systemctl is-enabled dm-cache-$name.service 2>&1)" "$(systemctl is-active dm-cache-$name.service 2>&1)"
  if ! sudo dmsetup info "$name-cache" >/dev/null 2>&1; then
    echo "  dm device not present"
    continue
  fi
  sudo dmsetup status "$name-cache" | awk '{split($7,a,"/"); printf "  cache blocks used %s of %s; read hits %s, read misses %s, write hits %s, write misses %s, demotions %s, promotions %s, dirty %s\n", a[1], a[2], $8, $9, $10, $11, $12, $13, $14}'
  src=$(findmnt -no SOURCE "$mnt" 2>/dev/null || true)
  if [ "$src" = "$dev" ]; then
    echo "  OK: mounted through cache ($(findmnt -no FSTYPE,UUID "$mnt"))"
    ok=$((ok + 1))
  else
    echo "  NOT ACTIVE: mounted from '${src:-nothing}'"
  fi
done
echo "active cached mounts: $ok / 2"
