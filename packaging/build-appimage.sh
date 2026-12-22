#!/bin/bash
# Baut das AppImage. Laufzeit und GTK-Bibliotheken stammen aus dem alten AppImage,
# Python fliegt raus, dafür kommt das Rust-Programm hinein.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
base=${1:-$here/../Niri_Settings-2026.10.28-x86_64.AppImage}
ver=$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/Cargo.toml" | head -1)
out=$here/../Niri_Settings-$ver-x86_64.AppImage
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

(cd "$here" && RUSTFLAGS="-C target-cpu=x86-64" cargo build --release --locked)
off=$(python3 -I -c 'import struct,sys
h=open(sys.argv[1],"rb").read(64)
print(struct.unpack_from("<Q",h,40)[0]+struct.unpack_from("<H",h,58)[0]*struct.unpack_from("<H",h,60)[0])' "$base")
unsquashfs -q -n -o "$off" -d "$tmp/root" "$base" >/dev/null
r=$tmp/root
rm -rf "$r"/lib/python3* "$r"/lib/libpython* "$r"/lib/girepository-1.0 "$r"/lib/gstreamer-1.0 "$r"/bin/python* "$r"/shared/bin/python* "$r"/bin/gst-* "$r"/shared/bin/gst-* "$r"/bin/niri-settings
sed -i '/python3\|gstreamer/d' "$r/lib/lib.path"
install -m755 "$here/target/release/niri-settings" "$r/shared/bin/niri-settings"
ln "$r/sharun" "$r/bin/niri-settings"
cp "$here/packaging/niri-settings.svg" "$r/niri-settings.svg"
cp "$here/packaging/niri-settings.svg" "$r/.DirIcon"
sed "s/^X-AppImage-Version=.*/X-AppImage-Version=$ver/" "$here/packaging/niri-settings.desktop" > "$r/niri-settings.desktop"
# Jede benötigte Bibliothek muss im Paket liegen.
readelf -d "$r/shared/bin/niri-settings" | sed -n 's/.*NEEDED.*\[\(.*\)\]/\1/p' | while read -r l; do
  [ -e "$r/lib/$l" ] || { echo "fehlt im Paket: $l" >&2; exit 1; }
done
mksquashfs "$r" "$tmp/fs" -comp zstd -Xcompression-level 19 -root-owned -noappend -quiet -no-progress
head -c "$off" "$base" > "$tmp/app"; cat "$tmp/fs" >> "$tmp/app"
chmod +x "$tmp/app"; mv "$tmp/app" "$out"
ls -lh "$out"
