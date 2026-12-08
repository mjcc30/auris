#!/usr/bin/env bash
# Self-hosted GitHub Actions runner pool for mjcc30/auris (#163).
#
# Installs N runner agents on this machine (Linux, or the Debian WSL distro on
# the dev Windows box) and registers them as systemd services with the labels
#   self-hosted, linux, x64, auris-pc
# so CI jobs with `runs-on: [self-hosted, linux, x64, auris-pc]` land here.
#
# Usage (needs a registration token from repo -> Settings -> Actions -> Runners):
#   GITHUB_TOKEN=ghp_... ./tools/selfhosted-runner-setup.sh [agents_dir] [count]
#   # defaults: agents_dir=/mnt/c/Users/$USER/auris-runners (WSL) or ~/auris-runners, count=4
#
# Security: only same-repo PRs are routed here (fork guard in the workflows).
# The machine must stay on a trusted network; jobs run as the invoking user.
set -euo pipefail

REPO="mjcc30/auris"
LABELS="self-hosted,linux,x64,auris-pc"
AGENTS_DIR="${1:-$( [ -d /mnt/c ] && echo "/mnt/c/Users/$USER/auris-runners" || echo "$HOME/auris-runners" )}"
COUNT="${2:-4}"
TOKEN="${GITHUB_TOKEN:?set GITHUB_TOKEN to a PAT with repo scope}"

RUNNER_VERSION="$(curl -s https://api.github.com/repos/actions/runner/releases/latest | grep -oP '"tag_name": "\Kv[0-9.]+')"

# System deps for the job steps (setup-python manifest lacks Debian 13: use system python3)
sudo apt-get update -qq && sudo apt-get install -y -qq python3 libicu76 libasound2-dev pkg-config libssl-dev

# Rust toolchain for the jobs (dtolnay/rust-toolchain then only syncs components)
if ! command -v rustc >/dev/null 2>&1; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
fi
echo "actions-runner $RUNNER_VERSION -> $AGENTS_DIR x$COUNT"

# TMPDIR disque pour cargo-mutants : /tmp de WSL est un tmpfs trop petit
# pour 4 legs de build debug en parallele (mutants.yml, job `scoped`).
# Disque ext4 natif de la VM WSL, pas /mnt/c (DrvFs lent sur les petits fichiers).
mkdir -p /home/mjcc/auris-mutants-tmp

# Purge toutes les 15 min des répertoires cargo-mutants laissés par des legs
# terminés. Deux familles de répertoires dans auris-mutants-tmp :
# - cargo-mutants-* : tmp principal d'un leg (~10 Go avec debug=0, #349)
# - auris-*         : scratch par mutant (milliers de petits dirs, jamais purgés
#   avant -> 4000+ dirs et I/O dégradé sur le VHDX)
# SECURITE : ne purge jamais tant qu'un leg tourne (pgrep), et seulement > 3h.
cat > /usr/local/bin/auris-mutants-purge.sh <<'EOS'
#!/bin/bash
if pgrep -f "cargo-mutants mutants" > /dev/null 2>&1; then
  exit 0
fi
find /home/mjcc/auris-mutants-tmp -maxdepth 1 \( -name 'cargo-mutants-*' -o -name 'auris-*' \) -mmin +180 -exec rm -rf {} +
EOS
chmod 755 /usr/local/bin/auris-mutants-purge.sh
cat > /etc/systemd/system/auris-mutants-purge.service <<'EOS'
[Unit]
Description=Purge des repertoires cargo-mutants inutilises (pool auris-pc)
[Service]
Type=oneshot
ExecStart=/usr/local/bin/auris-mutants-purge.sh
EOS
cat > /etc/systemd/system/auris-mutants-purge.timer <<'EOS'
[Unit]
Description=Purge cargo-mutants toutes les 15 min
[Timer]
OnBootSec=2min
OnUnitActiveSec=15min
Persistent=true
[Install]
WantedBy=timers.target
EOS
systemctl daemon-reload
systemctl enable --now auris-mutants-purge.timer

BASE="$AGENTS_DIR/.base"
if [ ! -x "$BASE/bin/Runner.Listener" ]; then
  mkdir -p "$AGENTS_DIR"
  curl -sL -o "$AGENTS_DIR/runner.tar.gz" \
    "https://github.com/actions/runner/releases/download/$RUNNER_VERSION/actions-runner-linux-x64-${RUNNER_VERSION#v}.tar.gz"
  mkdir -p "$BASE" && tar xzf "$AGENTS_DIR/runner.tar.gz" -C "$BASE" --strip-components=1
  rm -f "$AGENTS_DIR/runner.tar.gz"
fi

new_registration_token() {
  curl -s -X POST -H "Authorization: token $TOKEN" -H "Accept: application/vnd.github+json" \
    "https://api.github.com/repos/$REPO/actions/runners/registration-token" \
    | grep -oP '"token": "\K[^"]+'
}

for i in $(seq 1 "$COUNT"); do
  AGENT="$AGENTS_DIR/agent$i"
  if [ -f "$AGENT/.runner" ]; then echo "agent$i already configured, skip"; continue; fi
  rm -rf "$AGENT" && cp -r "$BASE" "$AGENT"
  RT="$(new_registration_token)"
  (cd "$AGENT" && ./config.sh --url "https://github.com/$REPO" --token "$RT" \
     --name "auris-pc-$i" --labels "$LABELS" --work _work --unattended)
  echo "agent$i registered as auris-pc-$i"
done

# systemd units (persistent across reboots of the WSL distro / machine)
if command -v systemctl >/dev/null 2>&1 && [ "$(ps -p 1 -o comm=)" = "systemd" ]; then
  sudo tee /etc/systemd/system/auris-runner@.service >/dev/null <<EOF
[Unit]
Description=Auris self-hosted runner %i
After=network-online.target
Wants=network-online.target
[Service]
Type=simple
User=$USER
WorkingDirectory=$AGENTS_DIR/agent%i
ExecStart=$AGENTS_DIR/agent%i/run.sh
Restart=always
RestartSec=10
Environment=HOME=$HOME
Environment="PATH=$HOME/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
[Install]
WantedBy=multi-user.target
EOF
  sudo systemctl daemon-reload
  for i in $(seq 1 "$COUNT"); do sudo systemctl enable --now "auris-runner@$i"; done
  echo "services auris-runner@1..$COUNT enabled (systemctl status auris-runner@1)"
else
  echo "no systemd: start agents manually with: cd $AGENTS_DIR/agentN && ./run.sh"
fi
