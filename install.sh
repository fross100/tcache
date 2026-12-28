#!/usr/bin/env bash
# Build and install TCache: GUI (user), root helper, desktop entry and icon.
#
# Overridable for packaging / testing:
#   BIN_DIR      where tcache is installed             (default ~/.local/bin)
#   HELPER_PATH  where tcache-helper is installed      (default /usr/local/libexec/tcache-helper)
#   SUDOERS_FILE sudoers rule for the helper           (default /etc/sudoers.d/90-tcache)
#   APP_DIR      XDG applications dir                   (default ~/.local/share/applications)
#   ICON_DIR     hicolor scalable apps dir              (default ~/.local/share/icons/hicolor/scalable/apps)
#   SUDO         privilege command for the helper       (default sudo)
#   CARGO_TARGET_DIR  cargo target directory            (default target)
#   SKIP_HELPER=1  do not install the root helper
set -euo pipefail
cd "$(dirname "$0")"
MODE=install
if [ "${1:-}" = "--uninstall" ]; then MODE=uninstall; fi

DEFAULT_HELPER_PATH=/usr/local/libexec/tcache-helper
LEGACY_HELPER_PATH=/usr/local/libexec/optane-cache-helper
BIN_DIR=${BIN_DIR:-$HOME/.local/bin}
HELPER_PATH=${HELPER_PATH:-$DEFAULT_HELPER_PATH}
SUDOERS_FILE=${SUDOERS_FILE:-/etc/sudoers.d/90-tcache}
APP_DIR=${APP_DIR:-$HOME/.local/share/applications}
ICON_DIR=${ICON_DIR:-$HOME/.local/share/icons/hicolor/scalable/apps}
SUDO=${SUDO:-sudo}
TARGET=${CARGO_TARGET_DIR:-target}

if [ "$MODE" = "uninstall" ]; then
    rm -f "$BIN_DIR/tcache" "$BIN_DIR/optane-cache-gui" "$APP_DIR/tcache.desktop" "$APP_DIR/optane-cache.desktop" \
        "$ICON_DIR/tcache.svg" "$ICON_DIR/optane-cache.svg"
    echo "Removed  -> $BIN_DIR/tcache, desktop entry and icon"
    if [ "${SKIP_HELPER:-0}" != "1" ]; then
        $SUDO rm -f "$HELPER_PATH"
        if [ "$HELPER_PATH" = "$DEFAULT_HELPER_PATH" ]; then
            $SUDO rm -f "$LEGACY_HELPER_PATH"
        fi
        echo "Removed  -> $HELPER_PATH"
    fi
    cat <<'EON'

Kept on purpose (your cache and settings still work without the app):
  ~/.config/tcache/                  settings, benchmarks
  /var/lib/tcache/volumes.json       cache registry
  /etc/systemd/system/dm-cache-*.service, /etc/fstab, /etc/udev/rules.d/90-*tcache*-ignore.rules
  /etc/sudoers.d/90-tcache
To stop caching completely, deactivate each volume first, then remove those files.
EON
    exit 0
fi

echo "Building (release)..."
CARGO_TARGET_DIR="$TARGET" cargo build --release --bins

install -Dm755 "$TARGET/release/tcache" "$BIN_DIR/tcache"
echo "GUI      -> $BIN_DIR/tcache"

if [ "${SKIP_HELPER:-0}" != "1" ]; then
    $SUDO install -Dm755 "$TARGET/release/tcache-helper" "$HELPER_PATH"
    echo "Helper   -> $HELPER_PATH"
    REAL_USER=${SUDO_USER:-$(id -un)}
    SUDOERS_OK=0
    if command -v visudo >/dev/null 2>&1; then
        TMP_SUDOERS=$(mktemp)
        printf '%s ALL=(root) NOPASSWD: %s\n' "$REAL_USER" "$HELPER_PATH" > "$TMP_SUDOERS"
        if visudo -cf "$TMP_SUDOERS" >/dev/null 2>&1; then
            $SUDO install -Dm440 "$TMP_SUDOERS" "$SUDOERS_FILE"
            echo "Sudoers  -> $SUDOERS_FILE"
            SUDOERS_OK=1
        else
            echo "Warning: generated sudoers rule failed validation; passwordless access not updated" >&2
        fi
        rm -f "$TMP_SUDOERS"
    fi
    if [ "$HELPER_PATH" = "$DEFAULT_HELPER_PATH" ] && [ "$SUDOERS_OK" = 1 ]; then
        $SUDO rm -f "$LEGACY_HELPER_PATH" /etc/sudoers.d/90-optane-cache-gui
    fi
fi

mkdir -p "$APP_DIR" "$ICON_DIR"
# Replace __EXEC__ with the absolute GUI path so the entry works without ~/.local/bin in PATH.
sed "s|__EXEC__|$BIN_DIR/tcache|g" packaging/tcache.desktop.in > "$APP_DIR/tcache.desktop"
install -m644 packaging/tcache.svg "$ICON_DIR/tcache.svg"
rm -f "$APP_DIR/optane-cache.desktop" "$ICON_DIR/optane-cache.svg" "$BIN_DIR/optane-cache-gui"
echo "Desktop  -> $APP_DIR/tcache.desktop"
echo "Icon     -> $ICON_DIR/tcache.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

echo
echo "Done. Hyprland users: make sure ~/.config/hypr/hyprland.lua has"
echo '  o.window("^tcache$", { float = true, center = true, size = { 1220, 850 } })'
