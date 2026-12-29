#!/bin/bash
set -euo pipefail

APP_NAME="silicon-box"
BINARY_SRC="$PWD/../dist/silicon-box-linux-x86_64"
ICON_NAME="silicon-box.png"
ICON_SRC="$PWD/../assets/$ICON_NAME"
ICON_SIZE="96x96"
printf "Install for:\n[1] current user\n[2] whole system?\n"
read -r choice
case "$choice" in
1)
  BASE="$HOME/.local"
  SUDO=""
  ;;
2)
  BASE="/usr"
  SUDO="sudo"
  ;;
*)
  echo "Invalid choice" >&2; exit 1
  ;;
esac

$SUDO mkdir -p \
  "$BASE/bin" \
  "$BASE/share/applications" \
  "$BASE/icons/hicolor/${ICON_SIZE}/apps"

# Binary
$SUDO cp "$BINARY_SRC" "$BASE/bin/$APP_NAME"
$SUDO chmod 755 "$BASE/bin/$APP_NAME"

# Icon
$SUDO cp "$ICON_SRC" "$BASE/share/icons/hicolor/${ICON_SIZE}/apps/$ICON_NAME"

# .desktop file
$SUDO tee "$BASE/share/applications/$APP_NAME.desktop" >/dev/null <<EOF
[Desktop Entry]
Type=Application
Name=Silicon Box
GenericName=Sandbox
Comment=Locked down
Icon=silicon-box
Exec=silicon-box
Terminal=true
Categories=Utility;Development;Sandbox;
Keywords=code;coding;dev;Development;
EOF

echo "Done. $APP_NAME installed to $BASE"
