# Télécommande matérielle : boutons GPIO & récepteur IR (#43)

Auris peut être piloté par des **boutons physiques** (GPIO du Raspberry Pi) et
une **télécommande infrarouge** (récepteur + lircd), comme à l'ancienne —
sans ouvrir l'interface web.

| Interface | Plateforme | Mécanisme |
|---|---|---|
| Boutons GPIO | Linux uniquement (`/dev/gpiochip*`) | ioctl chardev GPIO |
| Récepteur IR | Unix (socket lircd) | socket `/run/lirc/lircd` |

Sans configuration, rien n'est activé : aucune broche n'est réservée, aucun
thread n'est lancé.

## Actions disponibles

`play_pause`, `play`, `pause`, `stop`, `next`, `prev`, `volume_up`,
`volume_down` (pas de 5, borné à `playback.max_volume`), `mute`.

## Configuration

Dans `config.toml` (data-dir d'Auris), section `[settings.hardware]` :

```toml
[settings.hardware]
gpio_chip = "gpiochip0"            # /dev/gpiochip0
lirc_socket = "/run/lirc/lircd"    # socket de lircd

# Bouton entre la broche BCM 17 et GND (pull-up interne)
[[settings.hardware.gpio_buttons]]
pin = 17
action = "play_pause"
pull = "up"                        # up (défaut) | down | none

[[settings.hardware.gpio_buttons]]
pin = 27
action = "next"

[[settings.hardware.gpio_buttons]]
pin = 22
action = "volume_up"

[[settings.hardware.gpio_buttons]]
pin = 23
action = "volume_down"

# Télécommande IR (noms de touches lircd, `irrecord` pour les lister)
[[settings.hardware.ir_keys]]
key = "KEY_PLAY"
action = "play_pause"

[[settings.hardware.ir_keys]]
key = "KEY_NEXTSONG"
action = "next"

[[settings.hardware.ir_keys]]
key = "KEY_PREVIOUSSONG"
action = "prev"

[[settings.hardware.ir_keys]]
key = "KEY_VOLUMEUP"
action = "volume_up"

[[settings.hardware.ir_keys]]
key = "KEY_VOLUMEDOWN"
action = "volume_down"

[[settings.hardware.ir_keys]]
key = "KEY_MUTE"
action = "mute"
```

- `pull = "up"` (défaut) : bouton entre la broche et **GND**, pull-up interne.
- `pull = "down"` : bouton entre la broche et **3,3 V**, pull-down interne.
- `pull = "none"` : aucun biais interne (résistance externe obligatoire).
- Les noms de touches IR sont **insensibles à la casse** (`key_play` = `KEY_PLAY`).

Redémarrer Auris après modification (les workers lisent la config au démarrage).

## GPIO : câblage et droits

Câblage typique (bouton poussoir) :

```
GPIO17 (broche physique 11) ──┬── bouton ── GND
                               │
                               └── (pull-up interne, pull = "up")
```

L'utilisateur qui lance Auris doit pouvoir ouvrir `/dev/gpiochip0` :

```bash
sudo usermod -aG gpio $USER    # puis se reconnecter
# ou règle udev persistante :
echo 'SUBSYSTEM=="gpio", MODE="0660", GROUP="gpio"' | sudo tee /etc/udev/rules.d/99-gpio.rules
sudo udevadm control --reload-rules
```

Les broches sont en **numérotation BCM** (GPIO17 = broche physique 11).
Détection de front avec debounce de 50 ms ; une erreur (chip absent) est
retentée toutes les 2 s, donc un HAT branché à chaud est toléré.

### Alternative sans lircd : overlay `gpio-key`

Pour un bouton play/pause sans config Auris, l'overlay Device Tree suffit :

```ini
# /boot/firmware/config.txt (ou /boot/config.txt)
dtoverlay=gpio-key,gpio=17,active_low=1,gpio_pull=up,label=play-pause,keycode= KEY_PLAY
```

Le noyau injecte alors une touche clavier ; Auris la reçoit via lirc/evdev
sans section `gpio_buttons`.

## IR : installer lircd

```bash
sudo apt install lirc
sudo systemctl enable --now lircd
# choisir la télécommande (ou utiliser irrecord pour la créer)
sudo irrecord -d /dev/lirc0 -f /etc/lirc/lircd.conf
sudo systemctl restart lircd
# vérifier que les lignes arrivent sur le socket :
sudo socat - UNIX-CONNECT:/run/lirc/lircd
# appuyer sur une touche -> "0000000000fe807f 00 KEY_PLAY <remote>"
```

Auris se connecte à `/run/lirc/lircd` (modifiable via `lirc_socket`) et ne
réagit qu'aux **pressions initiales** (`repeat == 0`) : les répétitions
automatiques de la télécommande sont ignorées. Si lircd n'est pas lancé, Auris
retente la connexion toutes les 2 s.

## Dépannage

| Symptôme | Cause probable |
|---|---|
| `IR: connexion à /run/lirc/lircd impossible` | lircd non installé/lancé, ou socket ailleurs (`lirc_socket`) |
| `GPIO: /dev/gpiochip0: Permission denied` | ajouter l'utilisateur au groupe `gpio` |
| `GPIO: ... Invalid argument` | broche BCM invalide ou déjà réservée (autre service) |
| Rien ne se passe | vérifier les logs (`auris serve --log-level debug`) : chaque appui loggue `IR: KEY_... -> action` ou `GPIO: broche N -> action` |
