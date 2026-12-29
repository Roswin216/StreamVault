#!/usr/bin/env sh
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR"

install -m 0755 "$SCRIPT_DIR/StreamVault" "$BIN_DIR/StreamVault"
install -m 0755 "$SCRIPT_DIR/streamvault-cli" "$BIN_DIR/streamvault-cli"
install -m 0644 "$SCRIPT_DIR/streamvault.svg" "$ICON_DIR/streamvault.svg"
sed "s|^Exec=StreamVault$|Exec=${BIN_DIR}/StreamVault|" "$SCRIPT_DIR/streamvault.desktop" > "$APP_DIR/streamvault.desktop"
chmod 0644 "$APP_DIR/streamvault.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed StreamVault to ${BIN_DIR}"
echo "Ensure ${BIN_DIR} is in your PATH (e.g. export PATH=\"\$HOME/.local/bin:\$PATH\")."
