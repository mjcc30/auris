#!/usr/bin/env bash
# Auris — installation Linux (Raspberry Pi OS / Debian / Ubuntu, aarch64 ou x86_64).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash
#       -> install UTILISATEUR par défaut, sans root (#422) :
#          ~/.local/bin/auris + service systemd --user (~/.config/systemd/user/auris.service)
#   sudo bash install.sh --system
#       -> install système : /usr/local/bin/auris + service systemd + helper sudoers
#          (voir docs/PACKAGING.md, verrouillé #422)
set -euo pipefail

REPO="mjcc30/auris"
BIN_NAME="auris"
PORT="${AURIS_PORT:-3000}"

log() { printf '\033[1;32m[auris]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[auris] ERREUR:\033[0m %s\n' "$*" >&2; exit 1; }

MODE="user"
for a in "$@"; do
  case "$a" in
    --user)   MODE="user" ;;
    --system) MODE="system" ;;
    *) printf 'usage: install.sh [--user|--system]\n' >&2; exit 64 ;;
  esac
done

if [ "$MODE" = "system" ]; then
  [ "$(id -u)" -eq 0 ] || die "L'install --system doit être exécutée en root (sudo)."
  INSTALL_DIR="/usr/local/bin"
  USER_NAME="auris"
  DATA_DIR="/var/lib/auris"
  SERVICE_FILE="/etc/systemd/system/auris.service"
  SYSTEMCTL="systemctl"
else
  [ "$(id -u)" -ne 0 ] || die "L'install --user s'exécute en utilisateur normal (pas root) — --system pour root."
  INSTALL_DIR="$HOME/.local/bin"
  DATA_DIR="$HOME/.local/share/auris"
  SERVICE_FILE="$HOME/.config/systemd/user/auris.service"
  SYSTEMCTL="systemctl --user"
  export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
fi

# --- Detection de l'architecture ----------------------------------------------
arch="$(uname -m)"

case "$arch" in
  aarch64|arm64) asset_arch="aarch64-unknown-linux-gnu" ;;
  x86_64|amd64)  asset_arch="x86_64-unknown-linux-gnu" ;;
  *) die "Architecture non supportée: $arch (attendu : aarch64 ou x86_64)." ;;
esac

# --- Release « nightly » (seul canal publie avant la v1.0.0, #285) ------------
# La prerelease roulante `nightly` est rebuild chaque nuit depuis main ; les
# releases stables v* (et les paquets .deb/.rpm/.flatpak/images) reviendront
# avec la v1.0.0.
version="nightly"
asset="$BIN_NAME-$asset_arch.tar.gz"
base="https://github.com/$REPO/releases/download/$version"
log "Téléchargement de $asset (release $version)…"

tmp="$(mktemp)"
curl -fsSL -H "User-Agent: auris-install" -o "$tmp" "$base/$asset" || die "Téléchargement de $asset echoue (release $version)."
sum="$(curl -fsSL -H "User-Agent: auris-install" "$base/checksums-$asset_arch.txt" | awk '{print $1}')"
[ -n "$sum" ] || die "Checksum introuvable pour $asset."
printf '%s  %s\n' "$sum" "$tmp" | sha256sum -c - || die "Checksum invalide pour $asset."
tmpbin="$(mktemp -d)"
tar -xzf "$tmp" -C "$tmpbin" || die "Archive $asset illisible."
chmod 755 "$tmpbin/$BIN_NAME"

# --- Installation du binaire ---------------------------------------------------
mkdir -p "$INSTALL_DIR"
log "Installation dans $INSTALL_DIR/$BIN_NAME…"
install -m 755 "$tmpbin/$BIN_NAME" "$INSTALL_DIR/$BIN_NAME"
rm -rf "$tmp" "$tmpbin"
"$INSTALL_DIR/$BIN_NAME" version

# --- ffmpeg (repli de décodage pour Opus/WMA/APE/TTA...) -----------------------
if ! command -v ffmpeg >/dev/null 2>&1; then
  if [ "$MODE" = "system" ]; then
    log "Installation de ffmpeg (repli pour les formats hors symphonia)…"
    apt-get update -qq && apt-get install -y -qq ffmpeg
  else
    log "ATTENTION : ffmpeg absent — installez-le (ex. apt install ffmpeg) pour les formats hors symphonia."
  fi
fi

# --- yt-dlp (source YouTube : recherche + lecture audio, #87) ------------------
if ! command -v yt-dlp >/dev/null 2>&1; then
  log "Installation de yt-dlp dans $INSTALL_DIR…"
  curl -fsSL -o "$INSTALL_DIR/yt-dlp" https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux_$([ "$asset_arch" = "aarch64-unknown-linux-gnu" ] && echo aarch64 || echo x86_64)
  chmod 755 "$INSTALL_DIR/yt-dlp"
fi

# --- Répertoires + utilisateur (système uniquement) ------------------------------
if [ "$MODE" = "system" ]; then
  if ! id "$USER_NAME" >/dev/null 2>&1; then
    log "Création de l'utilisateur système $USER_NAME…"
    useradd --system --home "$DATA_DIR" --shell /usr/sbin/nologin "$USER_NAME"
  fi
fi
mkdir -p "$DATA_DIR"
[ "$MODE" = "system" ] && chown -R "$USER_NAME:$USER_NAME" "$DATA_DIR"

# --- Configuration par défaut --------------------------------------------------
# La config se lit dans <data-dir>/config.toml (voir crates/auris/src/config.rs).
# Réinstallation : on garde la config existante, avec une sauvegarde datée.
if [ -f "$DATA_DIR/config.toml" ]; then
  cp -a "$DATA_DIR/config.toml" "$DATA_DIR/config.toml.bak-$(date +%Y%m%d-%H%M%S)"
  log "Config existante conservée (sauvegarde config.toml.bak-*)."
else
  log "Écriture de $DATA_DIR/config.toml…"
  cat > "$DATA_DIR/config.toml" <<EOF
# Configuration Auris — voir https://auris.audio/docs/SPECIFICATIONS
host = "0.0.0.0"
port = $PORT
volume = 80
auto_update = true
repo_owner = "mjcc30"
repo_name = "auris"

[[sources]]
id = "nas"
name = "NAS"
enabled = true
kind = "local"
path = "/mnt/nas/musique"

# Sources gratuites intégrées (v0.8) — zéro compte requis.
[[sources]]
id = "archive"
name = "Internet Archive"
enabled = true
kind = "archive"

[[sources]]
id = "deezer"
name = "Deezer · extraits 30 s"
enabled = true
kind = "deezer"
EOF
  [ "$MODE" = "system" ] && chown "$USER_NAME:$USER_NAME" "$DATA_DIR/config.toml"
  chmod 640 "$DATA_DIR/config.toml"
fi

# Avertissement si le point de montage NAS n'existe pas (la source « nas » restera vide).
if [ ! -d /mnt/nas/musique ]; then
  log "ATTENTION: /mnt/nas/musique n'existe pas — montez votre NAS (fstab/cifs) ou éditez $DATA_DIR/config.toml."
fi

# --- Service --------------------------------------------------------------------
log "Installation du service ($MODE)…"
mkdir -p "$(dirname "$SERVICE_FILE")"
if [ "$MODE" = "system" ]; then
  cat > "$SERVICE_FILE" <<EOF
[Unit]
Description=Auris — lecteur audiophile (style Volumio)
Documentation=https://auris.audio
After=network-online.target sound.target
Wants=network-online.target

[Service]
Type=simple
User=$USER_NAME
Group=$USER_NAME
ExecStart=$INSTALL_DIR/$BIN_NAME serve --data-dir $DATA_DIR
Environment=AURIS_PORT=$PORT
Restart=on-failure
RestartSec=5
# Le binaire met à jour automatiquement les sources NAS au démarrage.
AmbientCapabilities=CAP_SYS_NICE
Nice=-10

[Install]
WantedBy=multi-user.target
EOF
else
  cat > "$SERVICE_FILE" <<EOF
[Unit]
Description=Auris — lecteur audiophile (style Volumio)
Documentation=https://auris.audio
After=network-online.target sound.target

[Service]
Type=simple
ExecStart=$INSTALL_DIR/$BIN_NAME serve --data-dir $DATA_DIR
Environment=AURIS_PORT=$PORT
Restart=on-failure
RestartSec=5

[Install]
WantedBy=default.target
EOF
fi

if [ "$MODE" = "system" ] && [ -d /etc/sudoers.d ]; then
  SYSTEMCTL_BIN="$(command -v systemctl || echo /usr/bin/systemctl)"
  printf '%s ALL=(root) NOPASSWD: %s reboot, %s poweroff\n' "$USER_NAME" "$SYSTEMCTL_BIN" "$SYSTEMCTL_BIN" > /etc/sudoers.d/auris-power
  chmod 440 /etc/sudoers.d/auris-power
fi

$SYSTEMCTL daemon-reload
$SYSTEMCTL enable auris.service
$SYSTEMCTL restart auris.service
sleep 2
if $SYSTEMCTL --no-pager --quiet is-active auris.service 2>/dev/null; then
  log "Service auris actif."
else
  log "ATTENTION: le service ne répond pas encore. En install --user sur machine headless, activez le linger une fois en root : sudo loginctl enable-linger $USER"
  log "Sinon lancez manuellement : $INSTALL_DIR/$BIN_NAME serve --data-dir $DATA_DIR"
fi

ip="$(hostname -I 2>/dev/null | awk '{print $1}')"
log "Installation terminee (mode $MODE, version $version)."
log "Interface web: http://${ip:-localhost}:$PORT/"
if [ "$MODE" = "system" ]; then
  log "Commandes utiles: journalctl -u auris -f | systemctl restart auris | $INSTALL_DIR/$BIN_NAME --help"
else
  log "Commandes utiles: systemctl --user status auris | $INSTALL_DIR/$BIN_NAME --help"
  log "L'auto-mise a jour fonctionne sans aucun droit admin (binaire user-owned, re-exec self, #422)."
fi
