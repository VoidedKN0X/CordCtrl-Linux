#!/bin/sh
# Builds the phone release tarball: CordCtrl-Linux-<version>-aarch64-alpine.tar.gz
# (cordctrl, icon, desktop entry, install.sh).
set -eu
cd "$(dirname "$0")/.."
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
sh scripts/build-phone.sh --release --bin cordctrl >&2
R=target/release-pkg/CordCtrl-Linux-$V-aarch64-alpine
rm -rf "$R"; mkdir -p "$R"
cp target/aarch64-unknown-linux-musl/release/cordctrl "$R/"
cp data/com.vknxworks.CordCtrl.desktop data/com.vknxworks.CordCtrl.metainfo.xml data/icons/com.vknxworks.CordCtrl.png LICENSE "$R/"
cat > "$R/install.sh" <<'INST'
#!/bin/sh
# Installs CordCtrl for the current user (no root). Run on the phone:  sh install.sh
#   sh install.sh --uninstall   removes it again (sign out in the app first to end the sign-in)
# Needs GTK, libadwaita, the keyring, WebKitGTK (Discord's sign-in page) and GStreamer (videos,
# voice messages); most are on Phosh already:
#   sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0 gst-plugins-good gst-libav
set -eu
cd "$(dirname "$0")"
A=~/.local/share/applications/com.vknxworks.CordCtrl.desktop
if [ "${1:-}" = "--uninstall" ]; then
    rm -f ~/.local/bin/cordctrl "$A" ~/.local/share/icons/hicolor/256x256/apps/com.vknxworks.CordCtrl.png ~/.config/autostart/com.vknxworks.CordCtrl.desktop
    update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
    echo "CordCtrl removed. Its settings stay in ~/.config/cordctrl and pictures in ~/.cache/cordctrl until you delete them."
    exit 0
fi
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/256x256/apps
install -m 755 cordctrl ~/.local/bin/.cordctrl.new && mv -f ~/.local/bin/.cordctrl.new ~/.local/bin/cordctrl
sed "s#^Exec=cordctrl#Exec=$HOME/.local/bin/cordctrl#" com.vknxworks.CordCtrl.desktop > "$A"
install -m 644 com.vknxworks.CordCtrl.png ~/.local/share/icons/hicolor/256x256/apps/
update-desktop-database -q ~/.local/share/applications 2>/dev/null || true
gtk4-update-icon-cache -q -t -f ~/.local/share/icons/hicolor 2>/dev/null || true
echo "CordCtrl installed. Open it from the app grid and sign in."
INST
chmod +x "$R/install.sh" "$R/cordctrl"
tar -czf "$R.tar.gz" -C target/release-pkg "$(basename "$R")"
sha256sum "$R.tar.gz" | sed 's# .*/#  #' > "$R.tar.gz.sha256"
echo "$R.tar.gz"
