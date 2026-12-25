//! Sends the file of a track piece by piece, so that what a listener costs in
//! memory does not depend on the size of the file (#990). Every read, and the
//! opening, run on blocking threads: a share that hangs stalls nobody else.

use std::io::{self, Seek, SeekFrom};

use axum::body::{Body, Bytes};
use futures_util::{StreamExt, stream};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use auris_core::{AurisError, Track};
use auris_sources::ziparch::ZipMemberReader;
use auris_sources::{LiveStream, SeekRead, SourcesManager, linein::LineInStream, parse_src_uri};

use crate::{ApiResult, AppState, offload_io};

/// What one listener holds of the file at a time.
const PIECE: usize = 256 * 1024;

pub(crate) struct TrackFile {
    reader: Box<dyn SeekRead>,
    /// `None` for a radio or a line input: no end, so no length and no range.
    pub(crate) len: Option<u64>,
}

pub(crate) async fn open(s: &AppState, t: &Track) -> ApiResult<TrackFile> {
    let sources = s.sources.clone();
    let uri = t.uri.clone();
    let runtime = Handle::current();
    // The sender goes with this future when the client leaves. The opening is
    // then dropped too: one Spotify track is searched at a time (#832), and the
    // next one must not wait for a track nobody listens to any more.
    let (_waiting, left) = oneshot::channel::<()>();
    offload_io(move || {
        runtime.block_on(async {
            let opening = async {
                let mut reader = sources.open_uri(&uri).await?;
                let len = length(&sources, &uri, &mut reader).await?;
                Ok(TrackFile { reader, len })
            };
            tokio::select! {
                biased;
                _ = left => Err(AurisError::other("client parti avant l'ouverture")),
                file = opening => file,
            }
        })
    })
    .await
}

async fn length(
    sources: &SourcesManager,
    uri: &str,
    reader: &mut Box<dyn SeekRead>,
) -> Result<Option<u64>, AurisError> {
    // `as_any` on the box itself would name the box, not the reader
    let kind = (**reader).as_any();
    if kind.is::<LiveStream>() || kind.is::<LineInStream>() {
        return Ok(None);
    }
    // Seeking to the end of a compressed member decompresses all of it: the
    // directory of the archive already says its size.
    if kind.is::<ZipMemberReader>()
        && let Some((id, path)) = parse_src_uri(uri)
        && let Some(backend) = sources.backend(&id)
        && let Some(len) = backend.size(&path).await?
    {
        return Ok(Some(len));
    }
    Ok(Some(reader.seek(SeekFrom::End(0))?))
}

/// Next piece of the `left` bytes still due (`None`: as long as there are).
fn read_piece(reader: &mut dyn SeekRead, left: &mut Option<u64>) -> io::Result<Bytes> {
    let mut piece = vec![0; left.map_or(PIECE, |left| left.min(PIECE as u64) as usize)];
    let read = loop {
        match reader.read(&mut piece) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            read => break read?,
        }
    };
    if let Some(left) = left {
        if read == 0 && *left > 0 {
            // ending here would pass a cut file off as a whole one
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("file ended {left} bytes early"),
            ));
        }
        *left -= read as u64;
    }
    piece.truncate(read);
    Ok(piece.into())
}

impl TrackFile {
    /// `count` bytes from `first`; `None` sends a live stream as it comes.
    /// The first piece is read before answering, so that a file that cannot
    /// be read is still an error answer and not a broken transfer.
    pub(crate) async fn body(self, first: u64, count: Option<u64>) -> ApiResult<Body> {
        if count == Some(0) {
            return Ok(Body::empty());
        }
        let mut reader = self.reader;
        let (head, reader, left) = offload_io(move || {
            let mut left = count;
            if left.is_some() {
                reader.seek(SeekFrom::Start(first))?;
            }
            let head = match read_piece(&mut *reader, &mut left) {
                // an HTTP server that ignores `Range` only answers a read from
                // the start, which then holds its whole file: skip up to `first`
                Err(e) if first > 0 => {
                    reader.seek(SeekFrom::Start(0))?;
                    let mut before = io::Read::take(&mut reader, first);
                    if io::copy(&mut before, &mut io::sink())? < first {
                        return Err(e.into());
                    }
                    read_piece(&mut *reader, &mut left)?
                }
                head => head?,
            };
            Ok((head, reader, left))
        })
        .await?;
        // One blocking task per piece: a paused client holds no thread, and
        // the file closes as soon as the body is dropped.
        let rest = stream::try_unfold((reader, left), |(mut reader, mut left)| async move {
            if left == Some(0) {
                return Ok(None);
            }
            let (piece, reader, left) = tokio::task::spawn_blocking(move || {
                read_piece(&mut *reader, &mut left).map(|piece| (piece, reader, left))
            })
            .await
            .map_err(io::Error::other)??;
            Ok::<_, io::Error>((!piece.is_empty()).then_some((piece, (reader, left))))
        });
        Ok(Body::from_stream(
            stream::once(std::future::ready(Ok(head))).chain(rest),
        ))
    }
}
