#!/usr/bin/env bash
# Build a "full" Linux release: silicon-box bundled with QEMU and the
# libraries it needs, so nothing has to be installed on the target machine.
set -euo pipefail
cd "$(dirname "$0")/.."

# Keep the build machine's home directory out of the compiled binary.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$(pwd)=/src --remap-path-prefix=$HOME=/build"

cargo build --release

NAME=silicon-box-linux-full
OUT=dist/$NAME
rm -rf "$OUT"
mkdir -p "$OUT/bin" "$OUT/lib"

cp target/release/silicon-box "$OUT/bin/"

for tool in qemu-system-x86_64 qemu-img; do
    src=$(command -v "$tool") || { echo "missing $tool on this machine"; exit 1; }
    real=$(readlink -f "$src")
    cp "$real" "$OUT/bin/$tool"
    while read -r lib; do
        [ -f "$lib" ] && cp -n "$lib" "$OUT/lib/" || true
    done < <(ldd "$real" | grep -oE '/[^ ]+')
done

cat > "$OUT/silicon-box" <<'EOF'
#!/usr/bin/env bash
HERE=$(cd "$(dirname "$0")" && pwd)
export PATH="$HERE/bin:$PATH"
export LD_LIBRARY_PATH="$HERE/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
exec "$HERE/bin/silicon-box" "$@"
EOF
chmod +x "$OUT/silicon-box"

tar -C dist -czf "dist/$NAME.tar.gz" "$NAME"
echo "built: dist/$NAME.tar.gz"
