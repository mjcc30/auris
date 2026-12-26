#!/usr/bin/env bash
# Auris — désinstallation (Raspberry Pi OS / Debian / Ubuntu).
# Usage (without --user or --system, the account that runs the script decides):
#   sudo bash uninstall.sh [--system] [--purge]   # system install: /usr/local/bin + /var/lib/auris
#   bash uninstall.sh [--user] [--purge]          # user install (#422): ~/.local/bin + ~/.local/share/auris
# The data is kept unless --purge is given.
set -euo pipefail

BIN_NAME="auris"

log() { printf '\033[1;32m[auris]\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[auris] ERREUR:\033[0m %s\n' "$*" >&2; exit 1; }

MODE=""
PURGE=0
for a in "$@"; do
  case "$a" in
    --user)   MODE="user" ;;
    --system) MODE="system" ;;
    --purge)  PURGE=1 ;;
    *) printf 'usage: uninstall.sh [--user|--system] [--purge]\n' >&2; exit 64 ;;
  esac
done

if [ -z "$MODE" ]; then
  if [ "$(id -u)" -eq 0 ]; then
    MODE="system"
    log "Désinstallation système (--system), car lancée en root. Pour une installation utilisateur : relancez sans sudo (--user)."
  else
    MODE="user"
    log "Désinstallation pour votre compte seulement (--user), car lancée sans root. Pour une installation système : relancez avec sudo (--system)."
  fi
fi

if [ "$MODE" = "system" ]; then
  [ "$(id -u)" -eq 0 ] || die "La désinstallation --system doit être exécutée en root (sudo)."
  INSTALL_DIR="/usr/local/bin"
  USER_NAME="auris"
  DATA_DIR="/var/lib/auris"
  SERVICE_FILE="/etc/systemd/system/auris.service"
  SYSTEMCTL="systemctl"
else
  INSTALL_DIR="$HOME/.local/bin"
  USER_NAME="$(id -un)"
  DATA_DIR="$HOME/.local/share/auris"
  SERVICE_FILE="$HOME/.config/systemd/user/auris.service"
  SYSTEMCTL="systemctl --user"
  export XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
fi

if $SYSTEMCTL is-active --quiet auris.service 2>/dev/null; then
  log "Arrêt du service auris…"
  $SYSTEMCTL stop auris.service || true
fi
if $SYSTEMCTL is-enabled --quiet auris.service 2>/dev/null; then
  log "Désactivation du service…"
  $SYSTEMCTL disable auris.service || true
fi
if [ -f "$SERVICE_FILE" ]; then
  rm -f "$SERVICE_FILE"
  $SYSTEMCTL daemon-reload
  log "Service supprimé."
fi
if [ -f "$INSTALL_DIR/$BIN_NAME" ]; then
  rm -f "$INSTALL_DIR/$BIN_NAME"
  log "Binaire supprimé."
fi
# The previous program, kept by an update from the web page.
rm -f "$INSTALL_DIR/$BIN_NAME.old"
if [ "$MODE" = "system" ]; then
  rm -f /etc/sudoers.d/auris-power /etc/sudoers.d/auris-self-install /usr/local/sbin/auris-self-install
fi
if [ "$MODE" = "system" ] && id "$USER_NAME" >/dev/null 2>&1; then
  if [ "$PURGE" -eq 1 ]; then
    # Only the account made by install.sh: another home means someone's own (#1105).
    case "$(getent passwd "$USER_NAME")" in
      *:"$DATA_DIR":*) userdel "$USER_NAME" 2>/dev/null && log "Utilisateur $USER_NAME supprimé." || true ;;
      *) log "Utilisateur $USER_NAME conservé : il n'a pas été créé par Auris." ;;
    esac
    rm -rf "$DATA_DIR"
    log "Données ($DATA_DIR) supprimées (--purge)."
  else
    log "Utilisateur $USER_NAME conservé ; données conservées dans $DATA_DIR (réinstallez pour les réutiliser, ou --purge pour tout supprimer)."
  fi
elif [ "$PURGE" -eq 1 ]; then
  rm -rf "$DATA_DIR"
  log "Données utilisateur supprimées ($DATA_DIR, --purge)."
else
  log "Données conservées dans $DATA_DIR (--purge pour les supprimer)."
fi
log "Désinstallation terminée."
