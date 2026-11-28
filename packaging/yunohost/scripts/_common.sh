#!/bin/bash
# Variables communes au package Yunohost Auris (#109).
# Source par tous les scripts : `source "$(dirname "$0")/_common.sh"`

app=auris
final_path="/opt/$app"
data_dir="/var/lib/$app"
service_name="$app.service"

# Port interne du serveur web Auris (127.0.0.1 uniquement, nginx fait le proxy).
port=$(ynh_port_available 3000)

# Hôte du binaire selon l'arch.
case "$(dpkg --print-architecture)" in
    amd64) bin_asset="auris-x86_64-unknown-linux-gnu.tar.gz" ;;
    arm64) bin_asset="auris-aarch64-unknown-linux-gnu.tar.gz" ;;
    *)     ynh_die "Architecture non supportée (ni amd64 ni arm64)." ;;
esac
