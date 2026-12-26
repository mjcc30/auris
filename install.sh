#!/usr/bin/env bash
# Auris — installation Linux (Raspberry Pi OS / Debian / Ubuntu, x86_64, aarch64 ou armv7).
# Installs the latest stable release; --nightly asks for the nightly build.
#
# Usage (without --user or --system, the account that runs the script decides):
#   curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
#       -> system install, same as `sudo bash install.sh --system`:
#          /usr/local/bin/auris + systemd service + sudoers helper
#          (see docs/en/PACKAGING.md, #422)
#   curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash
#       -> user install, same as `bash install.sh --user`, no root needed (#422):
#          ~/.local/bin/auris + systemd --user service (~/.config/systemd/user/auris.service)
set -euo pipefail

REPO="mjcc30/auris"
BIN_NAME="auris"
PORT="${AURIS_PORT:-3000}"

log() { printf '\033[1;32m[auris]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[auris] ERREUR:\033[0m %s\n' "$*" >&2; exit 1; }

MODE=""
CHANNEL="stable"
for a in "$@"; do
  case "$a" in
    --user)    MODE="user" ;;
    --system)  MODE="system" ;;
    --nightly) CHANNEL="nightly" ;;
    *) printf 'usage: install.sh [--user|--system] [--nightly]\n' >&2; exit 64 ;;
  esac
done

if [ -z "$MODE" ]; then
  if [ "$(id -u)" -eq 0 ]; then
    MODE="system"
    log "Installation système (--system), car lancée en root. Pour un seul utilisateur : relancez sans sudo (--user)."
  else
    MODE="user"
    log "Installation pour votre compte seulement (--user), car lancée sans root. Pour toute la machine : relancez avec sudo (--system)."
  fi
fi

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
# Raspberry Pi OS 32-bit runs a 64-bit kernel: the build must match userland.
if [ "$arch" = "aarch64" ] && [ "$(getconf LONG_BIT)" = "32" ]; then
  arch="armv7l"
fi

case "$arch" in
  aarch64|arm64) asset_arch="aarch64-unknown-linux-gnu" ;;
  x86_64|amd64)  asset_arch="x86_64-unknown-linux-gnu" ;;
  armv7l|armv8l) asset_arch="armv7-unknown-linux-gnueabihf" ;;
  *) die "Architecture non supportée: $arch (attendu : x86_64, aarch64 ou armv7l)." ;;
esac

# --- Release --------------------------------------------------------------------
# The latest stable release; the rolling `nightly` prerelease with --nightly or
# while no stable release exists. GitHub says which by redirecting
# releases/latest to a tag, or to the release list when there is none. Any other
# answer stops the script: a network failure is not "no stable release".
version="nightly"
if [ "$CHANNEL" = "stable" ]; then
  latest="$(curl -sS -H "User-Agent: auris-install" -o /dev/null -w '%{http_code} %{redirect_url}' "https://github.com/$REPO/releases/latest")" \
    || die "GitHub injoignable : dernière version stable inconnue. Réessayez (ou --nightly)."
  case "$latest" in
    "302 https://github.com/$REPO/releases/tag/"*) version="${latest##*/}" ;;
    "302 https://github.com/$REPO/releases") log "Aucune version stable publiée : installation de la nightly." ;;
    *) die "Réponse inattendue de GitHub pour la dernière version stable ($latest). Réessayez (ou --nightly)." ;;
  esac
fi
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

# --- System packages ------------------------------------------------------------
# The binary links ALSA (libasound); ffmpeg decodes what symphonia does not. The
# yt-dlp that Auris fetches at the first YouTube use needs python3, except on
# aarch64.
missing=()
command -v ffmpeg >/dev/null 2>&1 || missing+=(ffmpeg)
if [ "$asset_arch" != "aarch64-unknown-linux-gnu" ] && ! command -v python3 >/dev/null 2>&1; then
  missing+=(python3)
fi
alsa_missing=0
case "$(ldd "$tmpbin/$BIN_NAME" 2>/dev/null)" in
  *"libasound.so.2 => not found"*) alsa_missing=1 ;;
esac
if [ "$MODE" = "system" ]; then
  if [ "${#missing[@]}" -gt 0 ] || [ "$alsa_missing" -eq 1 ]; then
    log "Installation des paquets nécessaires…"
    # `curl ... | sudo bash`: apt-get must not read the script from stdin.
    # One broken repository fails the update: `apt-get install` is the judge.
    apt-get update -qq </dev/null || log "ATTENTION : apt-get update a échoué (dépôt cassé ou injoignable ?). On continue avec les listes disponibles."
    if [ "$alsa_missing" -eq 1 ]; then
      # renamed in Debian 13 and Ubuntu 24.04
      if apt-cache show libasound2t64 >/dev/null 2>&1; then alsa=libasound2t64; else alsa=libasound2; fi
      apt-get install -y -qq "$alsa" </dev/null || die "Bibliothèque ALSA ($alsa) impossible à installer : réparez apt (sudo apt-get update), puis relancez."
    fi
    for package in "${missing[@]}"; do
      apt-get install -y -qq "$package" </dev/null || log "ATTENTION : $package non installé (sudo apt install $package). ffmpeg décode les formats hors symphonia, python3 fait tourner yt-dlp (YouTube)."
    done
  fi
else
  [ "$alsa_missing" -eq 0 ] || die "Bibliothèque ALSA absente : installez-la (sudo apt install libasound2t64, ou libasound2 avant Debian 13 / Ubuntu 24.04) puis relancez."
  [ "${#missing[@]}" -eq 0 ] || log "ATTENTION : absent(s) : ${missing[*]} (sudo apt install ${missing[*]}). ffmpeg décode les formats hors symphonia, python3 fait tourner yt-dlp (YouTube)."
fi

# --- Installation du binaire ---------------------------------------------------
mkdir -p "$INSTALL_DIR"
log "Installation dans $INSTALL_DIR/$BIN_NAME…"
install -m 755 "$tmpbin/$BIN_NAME" "$INSTALL_DIR/$BIN_NAME"
rm -rf "$tmp" "$tmpbin"
"$INSTALL_DIR/$BIN_NAME" version

# --- Répertoires + utilisateur (système uniquement) ------------------------------
if [ "$MODE" = "system" ]; then
  if ! id "$USER_NAME" >/dev/null 2>&1; then
    log "Création de l'utilisateur système $USER_NAME…"
    useradd --system --home "$DATA_DIR" --shell /usr/sbin/nologin "$USER_NAME"
  fi
  # The sound devices belong to root:audio.
  if getent group audio >/dev/null; then usermod -aG audio "$USER_NAME"; fi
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
  # Auris does not start with a local source whose folder is missing.
  nas_source=""
  if [ -d /mnt/nas/musique ]; then
    nas_source='
[[sources]]
id = "nas"
name = "NAS"
enabled = true
kind = "local"
path = "/mnt/nas/musique"
'
  fi
  cat > "$DATA_DIR/config.toml" <<EOF
# Configuration Auris — voir https://auris.audio/docs/SPECIFICATIONS
host = "0.0.0.0"
port = $PORT
volume = 80
auto_update = true
repo_owner = "mjcc30"
repo_name = "auris"
${nas_source}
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

# A kept config may still name the missing folder.
if [ ! -d /mnt/nas/musique ]; then
  if grep -qF '"/mnt/nas/musique"' "$DATA_DIR/config.toml"; then
    log "ATTENTION: /mnt/nas/musique n'existe pas et $DATA_DIR/config.toml le déclare : Auris ne démarrera pas sans lui (montez-le, ou retirez la source « nas »)."
  else
    log "Pas de /mnt/nas/musique : ajoutez votre dossier de musique depuis l'interface web (Sources)."
  fi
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

# --- Self-update from the web page (system install, #984) -------------------------
# The service may not replace its own program: a root helper does it, after its
# own check of the official checksum (docs/en/PACKAGING.md).
# Piped (`curl ... | bash`), the script has no folder: never use the current one.
packaging=""
if [ -n "${BASH_SOURCE[0]:-}" ]; then packaging="$(dirname "${BASH_SOURCE[0]}")/packaging"; fi
# Next to a script saved in /tmp, `packaging` may be another user's, and root
# would install their sudoers rule: use it only with the owner of the script.
if [ "$(stat -c %u "$packaging" 2>/dev/null || echo none)" != "$(stat -c %u "${BASH_SOURCE[0]:-}" 2>/dev/null)" ]; then packaging=""; fi
install_self_update() { # $1 = temporary folder
  local f
  for f in auris-self-install auris-self-install.sudoers; do
    if [ -n "$packaging" ] && [ -f "$packaging/$f" ]; then
      cp "$packaging/$f" "$1/$f" || return 1
    else
      curl -fsSL -H "User-Agent: auris-install" -o "$1/$f" "https://raw.githubusercontent.com/$REPO/main/packaging/$f" || return 1
    fi
  done
  # A broken rule can lock sudo for everyone.
  if command -v visudo >/dev/null 2>&1; then visudo -cqf "$1/auris-self-install.sudoers" || return 1; fi
  install -D -m 755 "$1/auris-self-install" /usr/local/sbin/auris-self-install \
    && install -D -m 440 "$1/auris-self-install.sudoers" /etc/sudoers.d/auris-self-install
}
if [ "$MODE" = "system" ]; then
  tmphelper="$(mktemp -d)"
  install_self_update "$tmphelper" \
    || log "ATTENTION : mise à jour depuis l'interface web non installée. Pour mettre à jour Auris, relancez ce script."
  rm -rf "$tmphelper"
fi

$SYSTEMCTL daemon-reload
$SYSTEMCTL enable auris.service
$SYSTEMCTL restart auris.service
sleep 2
if $SYSTEMCTL --no-pager --quiet is-active auris.service 2>/dev/null; then
  log "Service auris actif."
else
  log "ATTENTION: le service ne répond pas encore. En install --user sur machine headless, activez le linger une fois en root : sudo loginctl enable-linger $(id -un)"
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
