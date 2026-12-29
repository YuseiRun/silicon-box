#!/bin/bash
set -euo pipefail

install_qemu() {
  if [ "$SUDO" = "" ]; then
    echo "QEMU requires system-level install (root)."
    SUDO="sudo"
  fi

  if command -v pacman &>/dev/null; then
    $SUDO pacman -S --noconfirm qemu-desktop
  elif command -v apt &>/dev/null; then
    $SUDO apt-get install -y qemu-system-x86
  elif command -v dnf &>/dev/null; then
    $SUDO dnf install -y qemu-kvm
  elif command -v zypper &>/dev/null; then
    $SUDO zypper --non-interactive install qemu
  elif command -v apk &>/dev/null; then
    $SUDO apk add qemu-system-x86_64
  else
    echo "Unsupported package manager. Install QEMU manually." >&2
    return 1
  fi
}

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
  "$BASE/share/icons/hicolor/${ICON_SIZE}/apps"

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

install_qemu

echo "Done. $APP_NAME installed to $BASE"
