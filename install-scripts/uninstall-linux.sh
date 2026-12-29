#!/bin/bash
set -euo pipefail

APP_NAME="silicon-box"
ICON_NAME="silicon-box.png"
ICON_SIZE="96x96"
printf "Uninstall for:\n[1] current user\n[2] whole system?\n"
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

$SUDO rm -f \
  "$BASE/bin/$APP_NAME" \
  "$BASE/share/applications/$APP_NAME.desktop" \
  "$BASE/share/icons/hicolor/${ICON_SIZE}/apps/$ICON_NAME"

# Clean up empty dirs (optional)
$SUDO rmdir --ignore-fail-on-non-empty \
  "$BASE/share/icons/hicolor/${ICON_SIZE}/apps" \
  "$BASE/share/icons/hicolor/${ICON_SIZE}" \
  "$BASE/share/icons/hicolor" \
  "$BASE/share/icons" \
  "$BASE/share/applications" \
  "$BASE/bin" 2>/dev/null || true

echo "IMPORTANT!!: You must uninstall QEMU yourself"

echo "Uninstalled $APP_NAME from $BASE"
