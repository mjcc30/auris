//! Converted streams (#1086): what `format`, `maxBitRate` and `timeOffset`
//! ask of `stream`, and the ffmpeg process that does it.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use auris_core::{AudioFormat, MutexExt, Track};
use axum::{
    Router,
    body::{Body, Bytes},
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::stream;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinSet;

use super::{
    media::file_response,
    util::{param, suffix},
};
use crate::{AppState, file_stream, file_stream::TrackFile};

/// A format we convert to. Everything ffmpeg gets is written here.
#[derive(Debug, PartialEq)]
struct Format {
    name: &'static str,
    content_type: &'static str,
    /// Bit rate when the client gives none, in kb/s.
    kbps: u32,
    args: &'static [&'static str],
}

/// The first one is for a client that only gives a limit: every app reads it.
const FORMATS: [Format; 3] = [
    Format {
        name: "mp3",
        content_type: "audio/mpeg",
        kbps: 192,
        // the header with the length cannot be filled in a stream
        args: &["-c:a", "libmp3lame", "-write_xing", "0", "-f", "mp3"],
    },
    Format {
        name: "opus",
        content_type: "audio/ogg",
        kbps: 128,
        args: &["-c:a", "libopus", "-f", "ogg"],
    },
    Format {
        name: "aac",
        content_type: "audio/aac",
        kbps: 192,
        // it would keep the 96 kHz of a file, too much for these bit rates
        args: &["-c:a", "aac", "-ar", "48000", "-f", "adts"],
    },
];

/// Bit rates of MP3, good for the others too.
const KBPS: [u32; 14] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];

/// Conversions at once. Each one keeps a core busy, in bursts: one core is left
/// for the playback, so 3 on a Raspberry Pi.
static SLOTS: LazyLock<Arc<Semaphore>> = LazyLock::new(|| {
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    Arc::new(Semaphore::new((cores - 1).clamp(2, 8)))
});
/// How long a client waits for one of them.
const SLOT_WAIT: Duration = Duration::from_secs(5);

/// What a listener holds of the converted stream: up to 4 pieces.
const PIECE: usize = 64 * 1024;

pub(super) fn ffmpeg() -> Option<PathBuf> {
    auris_player::ffmpeg::ffmpeg_path().filter(|path| path.is_file())
}

#[derive(Debug, PartialEq)]
pub(super) struct Conversion {
    format: &'static Format,
    kbps: u32,
    /// Where to start, in seconds.
    pub(super) offset: u32,
}

/// Average bit rate of the sound in a file of `len` bytes, in kb/s.
pub(super) fn sound_kbps(t: &Track, len: u64, cover: usize) -> Option<u32> {
    let secs = t.duration_secs.filter(|secs| *secs > 0.0)?;
    let bits = len.saturating_sub(cover as u64) as f64 * 8.0;
    Some((bits / secs / 1000.0) as u32)
}

impl Conversion {
    /// `None`: the file itself is what the client wants. `kbps` is the bit rate
    /// of the file, if known.
    pub(super) fn asked(
        params: &HashMap<String, String>,
        t: &Track,
        kbps: Option<u32>,
    ) -> Option<Self> {
        let number = |key| param(params, key)?.parse::<u32>().ok().filter(|n| *n > 0);
        let named = |name: &str| FORMATS.iter().find(|f| f.name.eq_ignore_ascii_case(name));
        let format = param(params, "format").unwrap_or("");
        if format.eq_ignore_ascii_case("raw") {
            return None;
        }
        // a format we do not have is a preference we cannot follow
        let (format, limit) = (named(format), number("maxBitRate"));
        if format.is_none() && limit.is_none() {
            return None;
        }
        let own = named(&match t.format {
            Some(
                AudioFormat::Pcm {
                    codec: Some(codec), ..
                }
                | AudioFormat::CodecOnly { codec },
            ) => codec.name().to_string(),
            _ => suffix(&t.uri),
        });
        let same_format = format.is_none_or(|f| Some(f) == own);
        // 5 %: the container and the tags are not sound
        let under_limit = limit.is_none_or(|l| kbps.is_some_and(|k| k <= l.saturating_add(l / 20)));
        let fits = same_format && under_limit;
        let offset = number("timeOffset").unwrap_or(0);
        if fits && offset == 0 {
            return None;
        }
        let format = format.or(own).unwrap_or(&FORMATS[0]);
        let kbps = limit.map_or(format.kbps, |limit| {
            let under = KBPS.iter().rev().find(|kbps| **kbps <= limit);
            *under.unwrap_or(&KBPS[0])
        });
        Some(Self {
            format,
            kbps,
            offset,
        })
    }

    fn args(&self, input: Input) -> Vec<OsString> {
        let (offset, kbps) = (self.offset.to_string(), format!("{}k", self.kbps));
        let before = [
            "-nostdin",
            "-loglevel",
            "quiet",
            "-threads",
            "1",
            "-protocol_whitelist",
            input.protocols,
            "-ss",
            &offset,
            "-i",
        ];
        let after = ["-map", "0:a:0", "-map_metadata", "-1", "-ac", "2", "-b:a"];
        let mut args: Vec<OsString> = before.map(Into::into).into();
        args.push(input.name);
        args.extend(after.map(Into::into));
        args.push(kbps.into());
        args.extend(self.format.args.iter().map(Into::into));
        args.push("pipe:1".into());
        args
    }

    /// `None` when nothing could be converted: no free slot, or a file ffmpeg
    /// cannot read.
    pub(super) async fn start(
        &self,
        ffmpeg: &Path,
        s: &AppState,
        t: &Track,
        file: TrackFile,
    ) -> Option<Response> {
        let slot = SLOTS.clone().acquire_owned();
        let Ok(Ok(slot)) = tokio::time::timeout(SLOT_WAIT, slot).await else {
            tracing::warn!("subsonic: too many conversions at once");
            return None;
        };
        let mut server = JoinSet::new();
        let input = match s.sources.local_path_for_uri(&t.uri) {
            Some(path) => Input {
                name: path.into(),
                protocols: "file",
            },
            None => serve(s, t, file, &mut server).await.ok()?,
        };
        let mut command = Command::new(ffmpeg);
        command
            .args(self.args(input))
            // it would send the requests for this machine to the proxy
            .env_remove("http_proxy")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!("subsonic: cannot start ffmpeg: {e}");
                return None;
            }
        };
        let mut out = child.stdout.take()?;
        let (tx, mut rx) = mpsc::channel::<io::Result<Bytes>>(2);
        tokio::spawn(async move {
            // both last as long as the process
            let _held = (slot, server);
            loop {
                let mut piece = Vec::with_capacity(PIECE);
                let read = tokio::select! {
                    // the client left, maybe while ffmpeg waits for the file
                    () = tx.closed() => break,
                    read = out.read_buf(&mut piece) => read,
                };
                let piece = match read {
                    Ok(0) => match child.wait().await {
                        Ok(status) if status.success() => break,
                        // ending here would pass a cut stream off as a whole one
                        status => Err(io::Error::other(format!("ffmpeg: {status:?}"))),
                    },
                    read => read.map(|_| piece.into()),
                };
                let last = piece.is_err();
                if tx.send(piece).await.is_err() || last {
                    break;
                }
            }
            // also waits for its end: no zombie
            let _ = child.kill().await;
        });
        let Some(Ok(first)) = rx.recv().await else {
            tracing::warn!("subsonic: ffmpeg cannot convert {}", t.id);
            return None;
        };
        let rest = stream::unfold((Some(first), rx), |(first, mut rx)| async move {
            let piece = match first {
                Some(first) => Ok(first),
                None => rx.recv().await?,
            };
            Some((piece, (None, rx)))
        });
        let content_type = [(header::CONTENT_TYPE, self.format.content_type)];
        Some((content_type, Body::from_stream(rest)).into_response())
    }
}

/// What ffmpeg reads.
struct Input {
    name: OsString,
    /// It opens nothing else, whatever the file refers to.
    protocols: &'static str,
}

/// Serves a file that is not on this machine to ffmpeg alone, which can then
/// jump in it: the index of an M4A is often at its end. `server` stops it.
async fn serve(
    s: &AppState,
    t: &Track,
    file: TrackFile,
    server: &mut JoinSet<()>,
) -> io::Result<Input> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    // nobody else can guess it
    let path = format!("/{}", uuid::Uuid::new_v4());
    let name = format!("http://{}{path}", listener.local_addr()?).into();
    // already open: finding a remote track again can be slow
    let opened = Arc::new(Mutex::new(Some(file)));
    let (s, t) = (s.clone(), t.clone());
    let app = Router::new().route(
        &path,
        get(async move |headers: HeaderMap| {
            let file = opened.lock_or_recover().take();
            let file = match file {
                Some(file) => file,
                None => file_stream::open(&s, &t).await?,
            };
            file_response(&t, file, &headers).await
        }),
    );
    server.spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(Input {
        name,
        protocols: "http,tcp",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(query: &[(&str, &str)], uri: &str, kbps: Option<u32>) -> Option<(String, u32, u32)> {
        let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
        let params = query.iter().map(own).collect();
        let t = Track::new(uri.into(), "s".into());
        let c = Conversion::asked(&params, &t, kbps)?;
        Some((c.format.name.into(), c.kbps, c.offset))
    }

    #[test]
    fn a_conversion_is_only_done_when_needed() {
        let (flac, mp3) = ("src://s/a.flac", "src://s/a.mp3");
        for (query, uri, kbps) in [
            (&[][..], flac, Some(900)),
            (&[("format", "raw"), ("maxBitRate", "64")], flac, Some(900)),
            (&[("format", "RAW")], flac, Some(900)),
            (&[("maxBitRate", "0")], flac, Some(900)),
            (&[("maxBitRate", "320")], mp3, Some(320)),
            (&[("maxBitRate", "320")], mp3, Some(336)),
            (&[("maxBitRate", "4294967295")], mp3, Some(336)),
            (&[("maxBitRate", "4294967296")], mp3, Some(336)),
            (&[("format", "mp3")], mp3, None),
            (&[("format", "wma")], mp3, None),
            (&[("timeOffset", "10")], flac, Some(900)),
            // the limit is respected and no other format is asked
            (&[("format", "mp3"), ("maxBitRate", "320")], mp3, Some(128)),
            (&[("maxBitRate", "320")], flac, Some(122)),
        ] {
            assert_eq!(asked(query, uri, kbps), None, "{query:?}");
        }
        for (query, uri, kbps, want) in [
            (&[("format", "mp3")][..], flac, None, ("mp3", 192, 0)),
            (&[("format", "Opus")], flac, None, ("opus", 128, 0)),
            (&[("format", "aac")], mp3, Some(128), ("aac", 192, 0)),
            (&[("maxBitRate", "128")], flac, Some(900), ("mp3", 128, 0)),
            (&[("maxBitRate", "320")], mp3, Some(337), ("mp3", 320, 0)),
            // unknown bit rate
            (&[("maxBitRate", "320")], mp3, None, ("mp3", 320, 0)),
            (
                &[("maxBitRate", "100")],
                "src://s/a.opus",
                Some(160),
                ("opus", 96, 0),
            ),
            // under the limit, but not the asked format
            (
                &[("format", "opus"), ("maxBitRate", "320")],
                mp3,
                Some(128),
                ("opus", 320, 0),
            ),
            (
                &[("format", "mp3"), ("maxBitRate", "192")],
                flac,
                Some(122),
                ("mp3", 192, 0),
            ),
            (&[("maxBitRate", "1")], flac, Some(900), ("mp3", 32, 0)),
            (&[("maxBitRate", "899")], flac, Some(999), ("mp3", 320, 0)),
            (
                &[("format", "wma"), ("maxBitRate", "64")],
                flac,
                Some(900),
                ("mp3", 64, 0),
            ),
            // fits, but only a conversion can start in the middle
            (
                &[("maxBitRate", "320"), ("timeOffset", "7")],
                mp3,
                Some(128),
                ("mp3", 320, 7),
            ),
        ] {
            let want = Some((want.0.to_string(), want.1, want.2));
            assert_eq!(asked(query, uri, kbps), want, "{query:?} {uri}");
        }
    }

    #[test]
    fn the_codec_wins_over_the_extension() {
        let params = HashMap::from([("format".to_string(), "aac".to_string())]);
        let mut t = Track::new("src://s/a.m4a".into(), "s".into());
        assert!(Conversion::asked(&params, &t, None).is_some());
        let codec = auris_core::Codec::Aac;
        t.format = Some(AudioFormat::CodecOnly { codec });
        assert_eq!(Conversion::asked(&params, &t, None), None);
    }

    #[test]
    fn the_cover_is_not_sound() {
        let mut t = Track::new("src://s/a.mp3".into(), "s".into());
        assert_eq!(sound_kbps(&t, 1000, 0), None);
        t.duration_secs = Some(0.0);
        assert_eq!(sound_kbps(&t, 1000, 0), None);
        t.duration_secs = Some(100.0);
        assert_eq!(sound_kbps(&t, 1_600_000, 0), Some(128));
        assert_eq!(sound_kbps(&t, 2_600_000, 1_000_000), Some(128));
        assert_eq!(sound_kbps(&t, 10, 1_000), Some(0));
    }

    #[test]
    fn ffmpeg_gets_nothing_from_the_client() {
        let c = Conversion {
            format: &FORMATS[1],
            kbps: 96,
            offset: 10,
        };
        let input = Input {
            name: "/music/a b.flac".into(),
            protocols: "file",
        };
        let args = c.args(input);
        let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args.join("|"),
            "-nostdin|-loglevel|quiet|-threads|1|-protocol_whitelist|file|-ss|10|-i|\
             /music/a b.flac|-map|0:a:0|-map_metadata|-1|-ac|2|-b:a|96k|-c:a|libopus|\
             -f|ogg|pipe:1"
        );
    }
}
