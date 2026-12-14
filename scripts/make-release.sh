#!/bin/sh
# Builds the phone release tarball: TubeCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (tubectrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release
R=target/release-pkg/TubeCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/tubectrl "$R/"
cp data/com.vknxworks.TubeCtrl.desktop data/icons/com.vknxworks.TubeCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs TubeCtrl for the current user (no root). Run on the phone:  sh install.sh
# Needs GTK, libadwaita, the keyring (app lock) and GStreamer with its good, bad (DASH, HLS) and
# libav plugins and the GTK 4 video sink (most are on Phosh already):
#   sudo apk add gtk4.0 libadwaita gnome-keyring gst-plugins-good gst-plugins-bad gst-libav gst-plugins-rs-gtk4 gst-plugins-rs-dav1d
set -eu
cd "$(dirname "$0")"
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 tubectrl ~/.local/bin/.tubectrl.new && mv -f ~/.local/bin/.tubectrl.new ~/.local/bin/tubectrl
sed "s#^Exec=tubectrl#Exec=$HOME/.local/bin/tubectrl#" com.vknxworks.TubeCtrl.desktop > ~/.local/share/applications/com.vknxworks.TubeCtrl.desktop
install -m 644 com.vknxworks.TubeCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
echo "TubeCtrl installed. Open it from the app grid; Settings → Links makes it the app for YouTube links."
INST
chmod +x "$R/install.sh"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
