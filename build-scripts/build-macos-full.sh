#!/usr/bin/env bash
# Build a "full" macOS release: silicon-box bundled with QEMU and its
# non-system libraries. Needs QEMU installed (e.g. brew install qemu).
#
# Note: only the direct dylib dependencies of the QEMU binaries are
# copied - transitive dependencies must exist on the target machine.
set -euo pipefail
cd "$(dirname "$0")/.."

# Keep the build machine's home directory out of the compiled binary.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$(pwd)=/src --remap-path-prefix=$HOME=/build"

cargo build --release

NAME=silicon-box-macos-full
OUT=dist/$NAME
rm -rf "$OUT"
mkdir -p "$OUT/bin" "$OUT/lib"

cp target/release/silicon-box "$OUT/bin/"

QEMU_PREFIX=${QEMU_PREFIX:-$(brew --prefix qemu 2>/dev/null || echo /opt/homebrew/opt/qemu)}
for tool in qemu-system-x86_64 qemu-img; do
    src="$QEMU_PREFIX/bin/$tool"
    [ -x "$src" ] || { echo "missing $src - install qemu first"; exit 1; }
    cp "$src" "$OUT/bin/"
    while read -r lib; do
        case "$lib" in
            /usr/lib/*|/System/*) ;;
            *) cp -n "$lib" "$OUT/lib/" 2>/dev/null || true ;;
        esac
    done < <(otool -L "$src" | awk 'NR>1 {print $1}')
done

cat > "$OUT/silicon-box" <<'EOF'
#!/usr/bin/env bash
HERE=$(cd "$(dirname "$0")" && pwd)
export PATH="$HERE/bin:$PATH"
export DYLD_LIBRARY_PATH="$HERE/lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
exec "$HERE/bin/silicon-box" "$@"
EOF
chmod +x "$OUT/silicon-box"

tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
echo "built: dist/$NAME.tar.gz"
