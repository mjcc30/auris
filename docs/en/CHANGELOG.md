# Changelog

## 0.9.1

0.9.0 was only published as a Docker image: its [own notes](RELEASE-NOTES-0.9.0.md) apply to this version too.

### Before you update

- The first start moves the covers of an existing library out of its index, once, in the background. This needs 512 MB of free disk space; with less, covers still show and Auris tries again at the next start. On a Raspberry Pi with 16,622 tracks it took 6 min 36 s and wrote 9.4 GB (#961).
- No full rescan is needed: missing albums and artists are repaired at the first start (#969). Two exceptions: DSF and DFF files show their tags only after a scan (#831), and coming from 0.8.0 some albums stay empty until one (#945).
- Changing the library (favorites, playlists, scans) now needs 64 MB of free disk space. Below that, Auris refuses the change with a message, and playback goes on. A completely full disk at the first start can still prevent the next one, until you free some space (#977).
- An install that names no update channel now follows the stable one. A channel already saved in your settings is kept, nightly included (#979).
- With Docker, update by pulling the new image: Auris no longer replaces itself inside the container (#960).
- Going back to an older version loses only the covers, until a scan (#961).

### New

- The queue and the position in the track survive a restart, and shuffle plays every track once (#842).
- Remote access from the settings, over HTTPS with Tailscale (#857). On a Linux server Auris can install and run Tailscale itself (#877, #892).
- Paste a Spotify link in Search to get its cover, artist, year and full track list (#887, #888), or its 30-second previews without an account (#878).
- Deezer tracks play in full when a matching copy is found, else the 30-second preview; the first sound can take about 26 s (#891).
- Choose the order in which streaming sources are searched (#883). This order was not measured on a real Spotify link.
- Web radios that send the song title show artist, title and lyrics (#920).
- Subsonic apps can star several items and manage playlists (#927). No real app was tried.
- `auris status`, `start`, `stop`, `restart`, `reload` and `logs` manage the running server (#936).
- Two new themes, Timon and Timon Light (#950), and gold outlined buttons (#964). Not tried on a real phone.

### Fixed

- Large libraries use far less memory and disk: 1,728 MB to 91 MB of memory after showing 4,000 covers, 2,939 MB to 194 MB of disk, on a copy of a real library (#961).
- A nearly full disk no longer destroys the library index (#977). Tested on small disks held in memory, not on a full SD card.
- Fewer clicks from the DAC between tracks, on pause and on stop, on Linux (#818) and with DSD (#827); a change of sample rate can still click. The DSD part had not been listened to on a real DAC when it was merged.
- A USB DAC switched off and on again is picked up by itself (#817) and is listed once (#825).
- DFF files open with left and right in place (#819, no real DFF file was played), and DSF and DFF tags are read (#831, #835).
- Play works again after a stop (#824), and quick keyboard shortcuts are no longer undone (#937).
- Spotify playlists no longer skip track after track when YouTube refuses (#851, not measured on a real playlist). YouTube playback installs on 32-bit ARM (#890).
- Subsonic apps can sign in when an access token is set (#913) and open the album or artist of a song (#945, no real app tried).
- Track rows keep their buttons on one line on a computer (#980), the light theme is readable (#944, #954), and the install offer no longer covers the player on a phone (#930). Not tried on a real phone.
- Remote access works when the address is typed without `https://` (#962) and leaves port 443 to a program already using it (#972).
- The Docker image holds the current web interface (#953). The arm64 image was not tried.
