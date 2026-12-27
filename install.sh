#!/usr/bin/env bash
# Build and install Optane Cache: GUI (user), root helper, desktop entry and icon.
#
# Overridable for packaging / testing:
#   BIN_DIR      where optane-cache-gui is installed   (default ~/.local/bin)
#   HELPER_PATH  where optane-cache-helper is installed (default /usr/local/libexec/optane-cache-helper)
#   APP_DIR      XDG applications dir                   (default ~/.local/share/applications)
#   ICON_DIR     hicolor scalable apps dir              (default ~/.local/share/icons/hicolor/scalable/apps)
#   SUDO         privilege command for the helper       (default sudo)
#   CARGO_TARGET_DIR  cargo target directory            (default target)
#   SKIP_HELPER=1  do not install the root helper
set -euo pipefail
cd "$(dirname "$0")"
MODE=install
if [ "${1:-}" = "--uninstall" ]; then MODE=uninstall; fi

BIN_DIR=${BIN_DIR:-$HOME/.local/bin}
HELPER_PATH=${HELPER_PATH:-/usr/local/libexec/optane-cache-helper}
APP_DIR=${APP_DIR:-$HOME/.local/share/applications}
ICON_DIR=${ICON_DIR:-$HOME/.local/share/icons/hicolor/scalable/apps}
SUDO=${SUDO:-sudo}
TARGET=${CARGO_TARGET_DIR:-target}

if [ "$MODE" = "uninstall" ]; then
    rm -f "$BIN_DIR/optane-cache-gui" "$APP_DIR/optane-cache.desktop" "$ICON_DIR/optane-cache.svg"
    echo "Removed  -> $BIN_DIR/optane-cache-gui, desktop entry and icon"
    if [ "${SKIP_HELPER:-0}" != "1" ]; then
        $SUDO rm -f "$HELPER_PATH"
        echo "Removed  -> $HELPER_PATH"
    fi
    cat <<'EON'

Kept on purpose (your cache and settings still work without the app):
  ~/.config/optane-cache/            settings, benchmarks
  /var/lib/optane-cache/volumes.json cache registry
  /etc/systemd/system/dm-cache-*.service, /etc/fstab, /etc/udev/rules.d/90-optane-cache-ignore.rules
  /etc/sudoers.d/90-optane-cache-gui
To stop caching completely, deactivate each volume first, then remove those files.
EON
    exit 0
fi

echo "Building (release)..."
CARGO_TARGET_DIR="$TARGET" cargo build --release --bins

install -Dm755 "$TARGET/release/optane-cache-gui" "$BIN_DIR/optane-cache-gui"
echo "GUI      -> $BIN_DIR/optane-cache-gui"

if [ "${SKIP_HELPER:-0}" != "1" ]; then
    $SUDO install -Dm755 "$TARGET/release/optane-cache-helper" "$HELPER_PATH"
    echo "Helper   -> $HELPER_PATH"
fi

mkdir -p "$APP_DIR" "$ICON_DIR"
# Replace __EXEC__ with the absolute GUI path so the entry works without ~/.local/bin in PATH.
sed "s|__EXEC__|$BIN_DIR/optane-cache-gui|g" packaging/optane-cache.desktop.in > "$APP_DIR/optane-cache.desktop"
install -m644 packaging/optane-cache.svg "$ICON_DIR/optane-cache.svg"
echo "Desktop  -> $APP_DIR/optane-cache.desktop"
echo "Icon     -> $ICON_DIR/optane-cache.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo
echo "Done. Hyprland users: make sure ~/.config/hypr/hyprland.lua has"
echo '  o.window("^optane-cache$", { float = true, center = true, size = { 1220, 850 } })'
