//! `albumart` and `readpicture`: the pictures of the library, in pieces.

use super::commands::Ctx;
use super::filter::place;
use super::protocol::{CmdResult, Code, ack, bad, number};
use crate::util::content_type_for_image;

/// Largest piece, whatever `binarylimit` allows: it bounds what a client that
/// reads slowly makes the server hold.
const MAX_PIECE: usize = 256 * 1024;

/// `albumart URI OFFSET`, and `readpicture` (`embedded`), which also tells the
/// type. Auris has one picture per song: both send it.
pub(super) async fn picture(ctx: &mut Ctx<'_>, args: &[String], embedded: bool) -> CmdResult {
    let offset: u64 = number(&args[1])?;
    let path = place(&args[0], &ctx.roots);
    let uri = ctx.roots.uri(&path).unwrap_or(path);
    let library = ctx.state.library.clone();
    let most = ctx.binary_limit.min(MAX_PIECE);
    let read = tokio::task::spawn_blocking(move || {
        let song = library.get_by_uri(&uri)?;
        Some(library.cover_part(&song, offset, most))
    });
    let read = read
        .await
        .map_err(|e| ack(Code::System, format!("Cannot read the picture: {e}")))?;
    let part = match (read, embedded) {
        (Some(Some(part)), _) => part,
        (Some(None), true) => return Ok(()),
        (None, true) => return Err(ack(Code::NoExist, "No such song")),
        (_, false) => return Err(ack(Code::NoExist, "No file exists")),
    };
    if offset > part.size {
        return Err(bad("Bad file offset"));
    }
    ctx.out.pair("size", part.size);
    if embedded {
        ctx.out.pair("type", content_type_for_image("", &part.head));
    }
    ctx.out.binary(&part.bytes);
    Ok(())
}
