# Product requirements — Auris

This page says who Auris is for, what must work, and what we refuse. The *how* is in
[SPECIFICATIONS.md](SPECIFICATIONS.md), the *when* in [ROADMAP.md](ROADMAP.md).
When an idea and this page disagree, the idea waits or this page changes first.

## 1. The problem

A family that wants its music back from the streaming platforms has files on a NAS or a
disk, a good DAC in the living room, and a phone in every pocket. Today it has to choose
between a whole operating system to flash (Volumio, moOde), a server that does not play on
the DAC itself (Navidrome), and a paid product with a mandatory account (Roon). None of
them is as easy as the streaming app the family already knows.

**Auris in one sentence:** one free program that plays all your music, for the whole
household, on your DAC or on any screen, and just works.

## 2. Who it is for

| | Person | Has | Wants |
|---|---|---|---|
| **First** | The music lover who hosts the family's music | files on a NAS or a disk, a DAC, a Raspberry Pi or a small server | to leave the streaming platforms without the family missing them |
| **Served by the first** | The rest of the household | a phone, no wish to configure anything | to open Auris and find, play and keep their music as easily as before |
| Also welcome | The user of other apps | a Subsonic or MPD app they like | to keep that app, connected to Auris |

The first person can follow a guide and copy one command line; they do not read logs. The
others never see a setting they need to understand.

## 3. It just works

The rule above all the others, the way VLC does it: **you give Auris some music, it plays.
Everywhere, every time.**

- Any usual file plays, whatever its format, its tags or its name.
- Any recent browser, phone or computer in the house works, with nothing to install.
- The right settings are found alone. A setting exists only when Auris cannot know.
- When a way fails, Auris tries another one before it shows an error.
- When nothing works, it says why and what to do, in words the family understands.
- A failure in one feature never stops the music.

## 4. What must work perfectly

These uses decide whether Auris is good. A bug here comes before any other bug of the same
priority, and before any feature.

1. **Install and hear music in ten minutes**, on a Raspberry Pi, a PC or a NAS.
2. **Play an album from the NAS on the DAC**, bit-perfect, without a gap, a click or a wrong title.
3. **Find a track or an album** in a large library as fast as one types.
4. **Drive it from a phone**: play, queue, volume, always showing what is really playing.
5. **Listen on the device in hand** (phone or browser) instead of the DAC.
6. **Play a web radio, a podcast or a pasted link** the same way as a file.
7. **Leave it running for months**: it starts alone, survives a missing NAS, and updates
   only when asked, without losing anything.

What the household needs next, once v1.0 is out:

8. **Each person has their own** favorites, playlists and history (#995, #996).
9. **Two people listen at once**: a phone never cuts the DAC of the living room (#993, #994).
10. **Leave a platform without starting again**: bring one's playlists and favorites into
    Auris (#841, #843).
11. **Ask for the music that is missing**: search an album, keep it on a wish list, and let
    Lidarr bring it when there is one (#1068).
12. **Any device finds its place**: a PC, a NAS, a Raspberry Pi, a TV or a phone holds the
    music, plays it or drives the others, one role or several, at home and away, without
    another program to install (#1137). The apps that work today go on working.

## 5. Principles

- **The sound first.** Nothing touches the samples unless the user asks for it, and the
  interface says when something does.
- **Yours.** No mandatory account, no usage data sent, everything in one folder that can be
  saved and restored.
- **One program.** No database server or second service to install.
- **Open doors.** Subsonic, MPD, DLNA and plugins rather than a closed world.
- **Usable by everyone.** WCAG 2.1 AA, French and English.

## 6. What Auris does not do

- Host or sell music.
- Send any usage data.
- Serve several households, or be a public streaming server.
- Ship its own mobile app before v1.3: the web page and the Subsonic apps do the work.

**Music first.** Audiobooks (#528) are wanted, but have no version yet: they come after the
uses above. What they share with music and podcasts may come earlier.

Tag editor (#569): wanted, but later, and simple to use. It starts with one track or one
album (title, artist, album, year, picture), shows what will change and can be undone.
Editing many files at once comes only if that stays simple. Not before v1.0.

## 7. When v1.0 is ready

Criteria rather than a date: nobody is waiting for a day, and one bad first evening is
enough to send a family back to streaming. v1.0 adds no large feature. It comes in two steps.

| Criterion | Release candidate | v1.0 |
|---|---|---|
| Open bugs p0 to p2 on uses 1 to 7 | 0 | 0 |
| All open bugs (38 on 2026-12-30) | fewer than 15 | fewer than 15 |
| Running without a restart on the test Raspberry Pi | 14 days | 30 days |
| People outside the project who install it alone and hear music in ten minutes | 2 | 5 |
| A household uses it every day in place of a streaming app | 1, for 2 weeks | 2, for a month |
| Update from the previous stable version keeps library, playlists and settings | on the test machines | on every package |

Measured on a Raspberry Pi 4, for both steps:

| Measure | Target |
|---|---|
| Cold start until the page is served | under 2 s |
| Memory at rest | under 150 MB |
| Search in 15,000 tracks | under 100 ms |

Uses 1 to 7 can be done with a keyboard and a screen reader (#1036). Start and memory come
from the specification, the other numbers are new, and none has been measured for this page.
The date in the roadmap (2027-04-30) is a day to look at where we stand, not a promise.

## 8. How to use this page

1. A new idea names the person (section 2) and the use (section 4) it serves. If it serves
   none, it goes to the ideas list, not to a milestone.
2. The discussion before a feature starts from this page.
3. The page is read again at each minor version.
