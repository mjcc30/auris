# Changelog

## Unreleased

- System installs on Linux (`.deb`, `.rpm`, `install.sh --system`, disk images) update from **Settings → System**, on the stable and on the nightly channel, and "Restart Auris" no longer reports a failure (#984). **A system install of 0.9.1 or older must be updated by hand once**: install the new package, or run `install.sh` again. It needs `sudo` and `curl`, which the packages recommend.
- An install that cannot update itself (Windows after the installer, a Linux system without `sudo`) says how to update instead of failing with a technical message, and downloads nothing (#984).
- The `.deb`, the `.rpm` and the disk images can open the sound card: their service was not in the `audio` group. Installing the new package repairs an existing install (#1105).
- `apt remove` stops Auris, which kept running on port 3000, and `dnf remove` keeps your settings, library and playlists in `/var/lib/auris`. **The 0.9.1 `.rpm` still deletes them when you remove it**: install the new one over it (#1105).
- `apt purge`, `dnf remove` and `uninstall.sh --purge` no longer delete an `auris` account that was there before Auris (#1105).
- "Play all", "+ Queue" and "Play next" work on the albums and playlists of the online services (Qobuz, Tidal, Deezer, Jamendo, YouTube, Spotify), in their order. A folder with nothing to play says so and the queue stays as it is (#1134).
- Tracks of the online services (Deezer, Tidal, Jamendo, YouTube) keep their title, artist, album and duration as far as the service gives them, also when you play a single one, and their cover shows in the queue and the player (#1138).
- Volumio apps: "add to queue" and "replace and play" give the tracks of an online album or playlist, instead of one entry that cannot be played (#1139). Known problem: a track added right after "replace and play" or "clear queue" can still be lost (#1112).
- Qobuz: the discover tags are listed again and show their playlists (#1152).
- Qobuz: the search finds albums, artists and tracks again, and the results of one online service no longer hide those of the others (#1159).
- The radio button of a track or an artist works when MusicBrainz is busy or out of reach: the genre comes from your library first, and genres such as "Rap/Hip Hop", "R&B" or "Speed Metal" find a radio too. When there is none, the page says why in a plain sentence (#1132).
- After two quick changes of the volume, mute, repeat, shuffle or output, the older value no longer comes back for a moment, and MPD apps no longer keep it (#1113).
- Shared pages show their cover to visitors when an access token is set (#1111).
- Through the API, `"rules": null` makes a smart playlist a normal one (#1110).
- A fault in one feature (a request, a scan, a cover, a download, the lyrics) no longer stops the music, and a malformed Socket.IO packet no longer stops Auris. The program is larger for it: 31 MB instead of 19 MB on Windows (#1129).
- Auris starts again, with everything in the library, when the snapshot of its index is damaged. The damaged file is kept next to it as `damaged-…` (#1160).
- A favorite, a playlist, a rating, a bookmark or another change of yours is on the disk before Auris says it is saved: a crash no longer loses the last ones. If the disk refuses, you get an error and the change is not kept (#1160).
- Windows: changes to the library (playlists, scans) no longer slow down as much on a busy PC (#1121).

## 0.9.1

0.9.0 was only published as a Docker image: its [own notes](RELEASE-NOTES-0.9.0.md) apply to this version too.

### Before you update

- The first start moves the covers of an existing library out of its index, once, in the background. This needs 512 MB of free disk space; with less, covers still show and Auris tries again at the next start. On a Raspberry Pi with 16,622 tracks it took 6 min 36 s and wrote 9.4 GB (#961).
- No scan is needed to keep your library: missing albums and artists are repaired at the first start (#969), and the albums of a 0.8.0 library show their tracks at once (#1048). Press "Scan this source" once on each source to gain two things: the tags of DSF and DFF files (#831), and the year of tracks whose date starts with the day, such as `24-05-2019`, and of M4A and WMA dates (#1025). A scan also adds ReplayGain for Subsonic apps and reads the titles of Opus files (#1097).
- The Subsonic, MPD and DLNA settings are kept: with `mpd_port = 0`, MPD stays off until you switch it on in **Settings → Music apps**. An older version opens MPD again even if you switched it off there (#1100).
- Changing the library (favorites, playlists, scans) now needs 64 MB of free disk space. Below that, Auris refuses the change with a message, and playback goes on. A completely full disk at the first start can still prevent the next one, until you free some space (#977).
- An install that names no update channel now follows the stable one. A channel already saved in your settings is kept, nightly included (#979).
- `install.sh` now installs the latest stable release. To stay on the nightly when you run it again, add `--nightly` (#1013).
- On 32-bit ARM, an Auris installed before this version cannot update itself: replace the program by hand once. Later updates work (#1005, tried under emulation, not on a real 32-bit Raspberry Pi).
- `sudo bash uninstall.sh` now removes the system install, and with `--purge` it also deletes all its data in `/var/lib/auris` (#1043).
- With Docker, update by pulling the new image: Auris no longer replaces itself inside the container (#960).
- Going back to an older version loses only the covers, until a scan (#961).

### New

- The queue and the position in the track survive a restart, and shuffle plays every track once (#842).
- A page already seen shows at once, at the place where you left it, then refreshes in the background (#1067).
- The playing track is marked in every track list (#1006).
- Remote access from the settings, over HTTPS with Tailscale (#857). On a Linux server Auris can install and run Tailscale itself (#877, #892).
- Paste a Spotify link in Search to get its cover, artist, year and full track list (#887, #888), or its 30-second previews without an account (#878).
- Deezer tracks play in full when a matching copy is found, else the 30-second preview; the first sound can take about 26 s (#891).
- Choose the order in which streaming sources are searched (#883). This order was not measured on a real Spotify link.
- Web radios that send the song title show artist, title and lyrics (#920).
- Subsonic apps work much as with Navidrome: playlists, favorites, ratings, lyrics, bookmarks, a shared play queue, instant mixes and conversion to MP3, Opus or AAC with ffmpeg (#927, #1097). Methods that fail, out of 48 compared: 24 before, 5 now; on a Raspberry Pi an app reads all 16,632 songs in 2.5 s instead of never finishing. Tried with Symfonium 16.0.0, Tempus 4.35.0, Chora 1.32 and Outro 1.4.6; other apps should work, not tried. Mobile network, Android Auto, casting and a USB DAC on the phone were not tried.
- MPD apps: an album no longer opens empty in M.A.L.P.; search, folders, queue, playlists (the same as in the web page and Subsonic) and covers work, and the access token is the MPD password (#1096). Of 122 commands compared with MPD 0.24.4, 82 answered differently before, 7 now, on purpose or for what Auris does not do (consume mode, priorities, mixramp, bitrate in the status). Tried with M.A.L.P. 1.4.0 on an emulated Android phone and a Raspberry Pi; ncmpcpp, Cantata and other MPD apps were not tried.
- **Settings → Music apps** switches Subsonic, MPD and the DLNA speaker on or off without a restart, and shows the address to type (#1100). The access token does not protect the DLNA speaker.
- `auris status`, `start`, `stop`, `restart`, `reload` and `logs` manage the running server (#936).
- Two new themes, Timon and Timon Light (#950), and gold outlined buttons (#964). Not tried on a real phone.

### Faster and lighter

- Large libraries use far less memory and disk: 1,728 MB to 91 MB of memory after showing 4,000 covers, 2,939 MB to 194 MB of disk, on a copy of a real library (#961).
- A long queue no longer fills the memory. On a Raspberry Pi with 16,000 tracks in the queue: 218 to 39 MiB at start, and 6.0 to 0.7 s to add 1,000 tracks. With 3,000 tracks, the title follows a press on Next in 56 ms instead of 321 (Chromium, phone width) (#1051).
- Files sent to Subsonic apps and share links are no longer loaded whole: 324 to 18 MiB for one app that asks for a part of a 153 MiB file, on a Raspberry Pi. A file from a web server that ignores `Range` is still kept in memory (#1071).
- Long track lists open by parts, with a button for the rest: a genre of 3,588 tracks takes 1.5 s instead of 9.0 s in Chrome on an emulated Android phone (#1030).
- The Artists and Albums lists ask only for the pictures near the screen: 14 instead of 1,356 for 1,289 albums in WebKit, the engine of Safari (#1064). Not tried on an iPhone or an iPad.
- Stop, or Pause right after Next, answers at once while the next track is being prepared: 3.0 to 0.1 s on a Raspberry Pi (#1026).

### Fixed

Playback:

- "Play here": after a pause, the music starts again where it stopped, instead of skipping the length of the pause (#1073).
- "Play here": two moments of a track are no longer heard at once after a network cut, and old sound stops on Pause, Stop, Next or a jump (#1075). Neither fix was tried in Safari.
- Fewer clicks from the DAC between tracks, on pause and on stop, on Linux (#818) and with DSD (#827); a change of sample rate can still click. The DSD part had not been listened to on a real DAC when it was merged.
- A USB DAC switched off and on again is picked up by itself (#817) and is listed once (#825).
- DFF files open with left and right in place (#819, no real DFF file was played), and DSF and DFF tags are read (#831, #835).
- 24-bit ALAC files play and show in 24 bits: in exclusive mode on Windows the sound card was opened in 16 bits (#1093). Tracks already in the library are read again once, without a scan. A 24-bit track that follows a 16-bit one with gapless or crossfade still plays in 16 bits there (#1094).
- Play works again after a stop (#824), and quick keyboard shortcuts are no longer undone (#937).
- "Play all" works on very long lists: more than about 4,000 tracks were refused. A real library of 16,622 tracks now starts in 1.0 s on a Raspberry Pi (#1057).
- YouTube tracks that did not start because their link was served only in part now start with a new link, about 2 s later on an umbrelOS machine (#1038).
- Spotify playlists no longer skip track after track when YouTube refuses (#851, not measured on a real playlist). YouTube playback installs on 32-bit ARM (#890).
- Every track now plays to its end, and the next one follows at once. 4 tracks of 10 s: 37.8 s before and 40.0 s now on the USB DAC of a Raspberry Pi, 28.9 s before and 40.0 s now with "Play here" (#1074). A jump close to the end no longer skips the next track (#1062).
- With a crossfade of 3 s, 3 tracks of 10 s last 24.1 s as expected (17.0 s before, on Windows), and a track shorter than the fade no longer blocks the list (#1074).
- Automix: playback on a sound card no longer stops for good after a change of track, and a track keeps its left and right sides (#1080). 3 tracks of 16 s stopped 2.8 s into the third one before, and play to the end now, on the USB DAC of a Raspberry Pi and on a USB sound card on Windows. "Play here" no longer skips most of the second track. Automix is off by default.
- Known limits of the crossfade, which is off by default: the next title shows about 3 s too early (#1078), a fade longer than about 2 s is cut (#1081), and the next track can burst to full volume during the fade when the two files have different formats (#1084).

Library and files:

- A nearly full disk no longer destroys the library index (#977). Tested on small disks held in memory, not on a full SD card.
- Auris starts when a music folder is missing, and uses it again once it is back (#1012). A network folder that hangs can still block the start (#1011).
- Downloads, radio recordings, CD rips and copies no longer write to the system disk when the music folder is missing: they stop and name the folder (#1024, #1032). An empty mount point looks like an empty folder and is still accepted. Not tried with a real USB disk.
- A download paused then resumed no longer holds its beginning twice (#1024).
- A genre or a decade opens from the home page instead of a blank page (#1019), and a genre written "Électro" and "électro" shows all its tracks (#1027).
- An album takes the year of its dated tracks when some have none (#1034).

Interface, apps and network:

- Track rows keep their buttons on one line on a computer (#980), the light theme is readable (#944, #954), and the install offer no longer covers the player on a phone (#930). Not tried on a real phone.
- Subsonic apps can sign in when an access token is set (#913) and open the album or artist of a song (#945).
- Favorites and playlist changes sent at the same time are no longer lost, from the web page too: of 40 favorites sent at once, 9 to 20 were kept, now all 40 (#1097).
- Remote access works when the address is typed without `https://` (#962) and leaves port 443 to a program already using it (#972).
- Error messages and the log no longer show the password or the private part of a stream link (#1056). A secret written in the path of a link, as some private podcasts do, stays visible.

Install:

- Windows gets an installer that works, `auris-setup-x64.exe`: no black window, no Visual C++ runtime needed, start at sign-in for every account (#1091), the Auris icon, and "Quit Auris" renamed "Stop Auris" (#1099). It is not signed; the SmartScreen warning, a real sign-in and a PC with two accounts were not tried. To update an install in Program Files, run the new installer.
- `install.sh` works on a clean Debian 12 or 13 and Ubuntu 24.04 and accepts 32-bit ARM (#1013), and `sudo bash` alone does the system install (#1043). Tried in containers and on a throwaway Debian 13, with ARM emulated; not on a real Raspberry Pi.
- The Docker image holds the current web interface (#953). The arm64 image was not tried.
