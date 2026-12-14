#!/bin/sh
# Builds gcompanion and adds it to the desktop's menu for the current user.
set -e
cd "$(dirname "$0")"
cargo build --release
data=${XDG_DATA_HOME:-$HOME/.local/share}
bin="$HOME/.local/bin"
install -Dm755 target/release/gcompanion "$bin/gcompanion"
install -Dm644 assets/gcompanion.svg "$data/icons/hicolor/scalable/apps/gcompanion.svg"
mkdir -p "$data/applications"
cat > "$data/applications/gcompanion.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=gcompanion
Comment=Gitara z efektami w sesji nagraniowej recordera
Icon=gcompanion
Exec=pw-jack $bin/gcompanion
Terminal=false
Categories=AudioVideo;Audio;
StartupWMClass=gcompanion
DESKTOP
gtk-update-icon-cache -q "$data/icons/hicolor" 2>/dev/null || true
update-desktop-database -q "$data/applications" 2>/dev/null || true
echo "Gotowe: gcompanion jest w menu programów ($bin/gcompanion)."
