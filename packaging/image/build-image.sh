#!/usr/bin/env bash
# build-image.sh — construit une image disque prête à flasher pour Auris.
#
#   sudo ./packaging/image/build-image.sh pc  v0.8.0 [sortie.img]   # PC x86_64 (Debian stable, BIOS/UEFI)
#   sudo ./packaging/image/build-image.sh rpi v0.8.0 [sortie.img]   # Raspberry Pi 4/5 (Raspberry Pi OS Lite arm64)
#
# L'image embarque le binaire Auris (release GitHub), le service systemd activé,
# et démarre directement sur l'interface web http://<ip>:3000/ (ssh actif sur rpi).
#
# Prérequis (hôte Linux x86_64, root) :
#   pc : debootstrap parted dosfstools xz-utils
#   rpi: kpartx parted xz-utils dpkg-dev curl ca-certificates   (pas besoin de qemu)
set -euo pipefail

log()  { printf '\033[1;32m[image]\033[0m %s\n' "$*"; }
die()  { printf '\033[1;31m[image] ERREUR:\033[0m %s\n' "$*" >&2; exit 1; }

TYPE="${1:-}"; VERSION="${2:-}"; OUT="${3:-}"
[ -n "$TYPE" ] && [ -n "$VERSION" ] || die "usage: $0 <pc|rpi> <version|latest> [sortie.img]"
REPO="mjcc30/auris"
PACKAGING="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-auris-$TYPE-$VERSION.img}"
WORK="$(mktemp -d /tmp/auris-image.XXXXXX)"
trap 'umount_quiet' EXIT

umount_quiet() {
  for d in "$WORK/mnt" "$WORK/mnt/boot" "$WORK/mnt/boot/firmware"; do
    mountpoint -q "$d" 2>/dev/null && umount -R "$d" 2>/dev/null || true
  done
  if [ -n "${LOOP:-}" ] && losetup "$LOOP" >/dev/null 2>&1; then
    kpartx -d "$LOOP" 2>/dev/null || true
    losetup -d "$LOOP" 2>/dev/null || true
  fi
  rm -rf "$WORK"
}

resolve_version() {
  if [ "$VERSION" = "latest" ]; then
    # #285/#394 : avant la v1.0.0 seule la prerelease `nightly` est publiée et
    # /releases/latest renvoie 404 (il ignore les prereleases) -> repli sur le tag nightly.
    VERSION="$(curl -fsSL -H 'User-Agent: auris-image' \
      "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null \
      | grep -o '"tag_name":[[:space:]]*"[^"]*"' | head -1 | cut -d'"' -f4 || true)"
    if [ -z "$VERSION" ]; then
      VERSION="$(curl -fsSL -H 'User-Agent: auris-image' \
        "https://api.github.com/repos/$REPO/releases/tags/nightly" \
        | grep -o '"tag_name":[[:space:]]*"[^"]*"' | head -1 | cut -d'"' -f4)"
    fi
    [ -n "$VERSION" ] || die "version introuvable (ni /releases/latest ni le tag nightly)"
  fi
  log "release: $VERSION"
}

download_deb() { # $1=arch (amd64|arm64) -> chemin local du .deb ; return 1 si la release n'en a pas (nightly)
  local arch="$1"
  local f="$WORK/auris_${VERSION#v}-1_$arch.deb"
  if curl -fsSL -H 'User-Agent: auris-image' -o "$f" \
      "https://github.com/$REPO/releases/download/$VERSION/auris_${VERSION#v}-1_$arch.deb"; then
    echo "$f"
  else
    rm -f "$f"
    return 1
  fi
}

download_bin() { # $1=target triple -> chemin du binaire extrait du tar.gz (release sans .deb, ex. nightly)
  local triple="$1"
  local tgz="$WORK/auris-$triple.tar.gz"
  curl -fsSL -H 'User-Agent: auris-image' -o "$tgz" \
    "https://github.com/$REPO/releases/download/$VERSION/auris-$triple.tar.gz" \
    || die "téléchargement du tar.gz $triple échoué (release $VERSION)"
  local sum
  sum="$(curl -fsSL -H 'User-Agent: auris-image' \
    "https://github.com/$REPO/releases/download/$VERSION/checksums-$triple.txt" \
    | grep -F "auris-$triple.tar.gz" | head -1 | awk '{print $1}')"
  [ -n "$sum" ] || die "checksum introuvable pour auris-$triple.tar.gz (release $VERSION)"
  echo "$sum  $tgz" | sha256sum -c - >/dev/null || die "sha256 invalide: $tgz"
  mkdir -p "$WORK/bin"
  tar -xzf "$tgz" -C "$WORK/bin"
  local bin
  # le tar.gz de la release ne conserve pas le bit x -> install -m 0755 le rétablit
  bin="$(find "$WORK/bin" -type f -name auris -print -quit)"
  [ -n "$bin" ] || die "binaire auris introuvable dans $tgz"
  echo "$bin"
}

write_unit() { # $1 = chemin du fichier unité systemd à écrire (contenu = packaging/rpm/auris.service)
  cat > "$1" <<'UNIT'
[Unit]
Description=Auris — lecteur audiophile (style Volumio)
Documentation=https://auris.audio
After=network-online.target sound.target
Wants=network-online.target

[Service]
Type=simple
User=auris
Group=auris
SupplementaryGroups=audio
ExecStart=/usr/local/bin/auris serve --data-dir /var/lib/auris
Restart=on-failure
RestartSec=5
AmbientCapabilities=CAP_SYS_NICE
Nice=-10

[Install]
WantedBy=multi-user.target
UNIT
}

write_default_config() { # $1=chroot prefix
  local root="$1/var/lib/auris"
  mkdir -p "$root"
  if [ ! -f "$root/config.toml" ]; then
    cat > "$root/config.toml" <<'CFG'
host = "0.0.0.0"
port = 3000
volume = 80
auto_update = true
power_control = true
repo_owner = "mjcc30"
repo_name = "auris"

[[sources]]
id = "nas"
name = "NAS"
enabled = true
kind = "local"
path = "/mnt/nas/musique"
CFG
  fi
  chown -R 999:999 "$root" 2>/dev/null || chown -R auris:auris "$root" 2>/dev/null || true
  chmod 640 "$root/config.toml" 2>/dev/null || true
}

write_power_sudoers() { # $1=chroot prefix — allows User=auris to reboot/poweroff via sudo -n systemctl (#771)
  mkdir -p "$1/etc/sudoers.d"
  printf 'auris ALL=(root) NOPASSWD: /usr/bin/systemctl reboot, /usr/bin/systemctl poweroff\n' > "$1/etc/sudoers.d/auris-power"
  chmod 440 "$1/etc/sudoers.d/auris-power"
}

install_self_update() { # $1=chroot prefix — self-update from the web page (#984); a nightly has no .deb to bring it
  install -D -m 755 "$PACKAGING/auris-self-install" "$1/usr/local/sbin/auris-self-install"
  install -D -m 440 "$PACKAGING/auris-self-install.sudoers" "$1/etc/sudoers.d/auris-self-install"
}

# ---------------------------------------------------------------------------
# PC x86_64 : Debian stable (bookworm) minimale + Auris, bootable BIOS/UEFI.
# ---------------------------------------------------------------------------
build_pc() {
  command -v debootstrap >/dev/null || die "debootstrap requis (apt install debootstrap)"
  command -v parted >/dev/null || die "parted requis"
  local size="${IMAGE_SIZE:-3G}"
  local img="$WORK/disk.img"
  log "création de l'image $TYPE ($size) -> $OUT"
  truncate -s "$size" "$img"
  parted -s "$img" mklabel msdos
  parted -s "$img" mkpart primary ext4 1MiB 100%
  LOOP="$(losetup --find --show --partscan "$img")"
  mkfs.ext4 -q -L AURIS "${LOOP}p1"
  mkdir -p "$WORK/mnt"
  mount "${LOOP}p1" "$WORK/mnt"

  log "debootstrap bookworm amd64…"
  debootstrap --arch=amd64 --variant=minbase bookworm "$WORK/mnt" http://deb.debian.org/debian

  mount --bind /dev "$WORK/mnt/dev"
  mount --bind /proc "$WORK/mnt/proc"
  mount --bind /sys "$WORK/mnt/sys"

  if deb="$(download_deb amd64)"; then
    cp "$deb" "$WORK/mnt/tmp/auris.deb"
  else
    # Release sans .deb (nightly : binaires seuls) -> binaire + unité systemd posés à la main.
    log "pas de .deb dans la release $VERSION -> fallback tar.gz x86_64"
    mkdir -p "$WORK/mnt/usr/local/bin" "$WORK/mnt/etc/systemd/system"
    install -m 0755 "$(download_bin x86_64-unknown-linux-gnu)" "$WORK/mnt/usr/local/bin/auris"
    write_unit "$WORK/mnt/etc/systemd/system/auris.service"
  fi
  chroot "$WORK/mnt" /bin/bash -e <<'CHROOT'
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends \
      ca-certificates libasound2 ffmpeg alsa-utils \
      grub-pc-bin grub2-common linux-image-amd64 openssh-server \
      systemd systemd-sysv dbus udev \
      locales sudo curl
    if [ -f /tmp/auris.deb ]; then dpkg -i /tmp/auris.deb || apt-get -f install -y -qq; rm -f /tmp/auris.deb; fi
    useradd --system --home /var/lib/auris --shell /usr/sbin/nologin auris 2>/dev/null || true
    systemctl enable auris.service || true
    # SSH actif pour l'admin ; root login désactivé (mot de passe par défaut Pi-style non requis ici).
    systemctl enable ssh
    # Locale UTF-8
    echo "fr_FR.UTF-8 UTF-8" > /etc/locale.gen
    locale-gen fr_FR.UTF-8 >/dev/null
    # Redimensionnement auto de la racine au premier boot
    cat > /usr/local/sbin/auris-resizefs <<'EOF'
#!/bin/sh
# Agrandit la partition racine si le disque est plus grand que l'image.
rootdev="$(findmnt -n -o SOURCE /)"
rootpart="${rootdev%[0-9]*}"; rootnum="${rootdev##*[!0-9]}"
if [ -b "$rootpart" ] && command -v growpart >/dev/null 2>&1; then
  growpart "$rootpart" "$rootnum" 2>/dev/null || true
  resize2fs "$rootdev" 2>/dev/null || true
fi
systemctl disable auris-resizefs.service >/dev/null 2>&1 || true
EOF
    chmod 755 /usr/local/sbin/auris-resizefs
    cat > /etc/systemd/system/auris-resizefs.service <<'EOF'
[Unit]
Description=Redimensionne la racine au premier boot
Before=local-fs.target
[Service]
Type=oneshot
ExecStart=/usr/local/sbin/auris-resizefs
[Install]
WantedBy=multi-user.target
EOF
    apt-get install -y -qq cloud-guest-utils 2>/dev/null || true
    systemctl enable auris-resizefs.service
    # Grub sur le disque (BIOS legacy ; l'UEFI fallback dépend du firmware)
    echo "auris-image" > /etc/hostname
    printf 'root=LABEL=AURIS console=tty1\n' > /etc/default/grub.d/99-auris.cfg
    update-grub >/dev/null 2>&1 || true
CHROOT
  # Installe grub sur la boucle (nécessite le device loop)
  grub-install --target=i386-pc --boot-directory="$WORK/mnt/boot" "$LOOP" >/dev/null 2>&1 \
    || log "ATTENTION: grub-install a échoué (image démarrera peut-être en UEFI seul)"

  write_default_config "$WORK/mnt"
  write_power_sudoers "$WORK/mnt"
  install_self_update "$WORK/mnt"

  umount "$WORK/mnt/dev" "$WORK/mnt/proc" "$WORK/mnt/sys"
  umount "$WORK/mnt"
  kpartx -d "$LOOP"; losetup -d "$LOOP"; LOOP=""
  mv "$img" "$OUT"
}

# ---------------------------------------------------------------------------
# Raspberry Pi : Raspberry Pi OS Lite (arm64) + .deb arm64 d'Auris + ssh actif.
# Pas de qemu : on extrait le .deb avec dpkg-deb -x (pas de postinst) et on crée
# l'utilisateur système + le symlink d'activation du service à la main. Le binaire
# arm64 s'exécutera nativement sur le Pi. (qemu-user-static n'existe plus dans les
# dépôts Ubuntu >= 24.04.)
# ---------------------------------------------------------------------------
build_rpi() {
  command -v kpartx >/dev/null || die "kpartx requis (apt install kpartx)"
  command -v dpkg-deb >/dev/null || die "dpkg-deb requis (apt install dpkg-dev)"
  # Dernière image Raspberry Pi OS Lite arm64 : on résout le listing (l'URL exacte
  # change à chaque release Raspberry Pi).
  local base_url="https://downloads.raspberrypi.com/raspios_lite_arm64/images"
  local dir img_xz_name src_url
  dir="$(curl -fsSL "$base_url/" | grep -oE 'href="[^"]+/"' | sed 's/href="//;s/"$//;s|/$||' | sort | tail -1)"
  img_xz_name="$(curl -fsSL "$base_url/$dir/" | grep -oE 'href="[^"]+\.img\.xz"' | sed 's/href="//;s/"$//' | sort | tail -1)"
  src_url="$base_url/$dir/$img_xz_name"
  [ -n "$img_xz_name" ] || die "image RPi OS Lite arm64 introuvable dans $base_url/"
  local img_xz="$WORK/raspios.img.xz"
  log "téléchargement de Raspberry Pi OS Lite arm64 ($dir/$img_xz_name)…"
  curl -fsSL -H 'User-Agent: auris-image' -o "$img_xz" "$src_url" || die "téléchargement RPi OS échoué ($src_url)"
  xz -dk -T0 "$img_xz"
  local img="${img_xz%.xz}"

  LOOP="$(losetup --find --show --partscan "$img")"
  kpartx -a "$LOOP"
  local map; map="/dev/mapper/$(basename "$LOOP")"
  mkdir -p "$WORK/mnt"
  mount "${map}p2" "$WORK/mnt"          # partition racine
  mkdir -p "$WORK/mnt/boot/firmware"
  mount "${map}p1" "$WORK/mnt/boot/firmware"  # partition boot FAT

  if deb="$(download_deb arm64)"; then
    log "extraction du .deb arm64 dans l'image (dpkg-deb -x, sans postinst)…"
    dpkg-deb -x "$deb" "$WORK/mnt"
  else
    # Release sans .deb (nightly : binaires seuls) -> binaire + unité systemd posés à la main.
    log "pas de .deb dans la release $VERSION -> fallback tar.gz aarch64"
    mkdir -p "$WORK/mnt/usr/local/bin" "$WORK/mnt/etc/systemd/system"
    install -m 0755 "$(download_bin aarch64-unknown-linux-gnu)" "$WORK/mnt/usr/local/bin/auris"
    write_unit "$WORK/mnt/etc/systemd/system/auris.service"
  fi

  # Utilisateur système auris (uid/gid 999, comme sur Debian/RPi OS)
  grep -q '^auris:' "$WORK/mnt/etc/passwd" || echo 'auris:x:999:999:Auris:/var/lib/auris:/usr/sbin/nologin' >> "$WORK/mnt/etc/passwd"
  grep -q '^auris:' "$WORK/mnt/etc/group" || echo 'auris:x:999:' >> "$WORK/mnt/etc/group"
  grep -q '^auris:' "$WORK/mnt/etc/shadow" || echo 'auris:!:19000:0:99999:7:::' >> "$WORK/mnt/etc/shadow"
  # shipped by the .deb, but missing in the tar.gz fallback (#398)
  mkdir -p "$WORK/mnt/var/lib/auris"
  chown 999:999 "$WORK/mnt/var/lib/auris"

  # Active auris.service et ssh au boot (équivalent systemctl enable, sans chroot arm64)
  mkdir -p "$WORK/mnt/etc/systemd/system/multi-user.target.wants"
  ln -sf /etc/systemd/system/auris.service "$WORK/mnt/etc/systemd/system/multi-user.target.wants/auris.service"
  ln -sf /lib/systemd/system/ssh.service "$WORK/mnt/etc/systemd/system/multi-user.target.wants/ssh.service" 2>/dev/null || true
  touch "$WORK/mnt/boot/firmware/ssh"   # ssh actif au premier boot

  write_default_config "$WORK/mnt"
  write_power_sudoers "$WORK/mnt"
  install_self_update "$WORK/mnt"

  umount "$WORK/mnt/boot/firmware" "$WORK/mnt"
  kpartx -d "$LOOP"; losetup -d "$LOOP"; LOOP=""
  mv "$img" "$OUT"
}

resolve_version
case "$TYPE" in
  pc)  build_pc ;;
  rpi) build_rpi ;;
  *) die "type inconnu: $TYPE (attendu: pc ou rpi)" ;;
esac

log "image prête: $OUT"
sha256sum "$OUT" > "$OUT.sha256"
log "sha256: $(cat "$OUT.sha256")"
log "flasher avec: xz -dkc $OUT.xz | sudo dd of=/dev/sdX bs=4M status=progress conv=fsync  (ou Raspberry Pi Imager)"
