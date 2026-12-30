//! Decoder of a track, closed with its last frame (#1074). The worker lives on
//! for a jump back, but a source still downloading (archive.org) goes before
//! the one of the next track, which then had nothing to play.

use auris_core::Result;

use crate::decoder::{ChunkData, Decoder};

pub(in crate::engine) struct UntilEnd<F> {
    /// `None` after the last frame, or after a failure.
    decoder: Option<Box<dyn Decoder>>,
    reopen: F,
}

impl<F: Fn() -> Result<Box<dyn Decoder>>> UntilEnd<F> {
    pub(super) fn new(decoder: Box<dyn Decoder>, reopen: F) -> Self {
        Self {
            decoder: Some(decoder),
            reopen,
        }
    }

    pub(super) fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let Some(decoder) = &mut self.decoder else {
            return Ok(None);
        };
        let chunk = decoder.next_chunk(max_frames);
        if !matches!(chunk, Ok(Some(_))) {
            self.decoder = None;
        }
        chunk
    }

    pub(super) fn seek(&mut self, secs: f64) -> Result<()> {
        let decoder = match &mut self.decoder {
            Some(decoder) => decoder,
            closed => closed.insert((self.reopen)()?),
        };
        let done = decoder.seek(secs);
        if done.is_err() {
            // it stayed where it was: at the start when just opened again (#1082)
            self.decoder = None;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use auris_core::AurisError;

    use super::*;
    use crate::decoder::{OutputSpec, TrackMeta};

    /// Plays one chunk, then ends or fails. `_open` is shared by those not
    /// closed yet.
    struct OneChunk {
        _open: Arc<()>,
        left: usize,
        fails: bool,
    }

    impl Decoder for OneChunk {
        fn spec(&self) -> OutputSpec {
            unreachable!()
        }
        fn duration_secs(&self) -> Option<f64> {
            unreachable!()
        }
        fn meta(&self) -> &TrackMeta {
            unreachable!()
        }
        fn next_chunk(&mut self, _: usize) -> Result<Option<ChunkData>> {
            if self.left == 0 && self.fails {
                return Err(AurisError::other("cut"));
            }
            let more = self.left > 0;
            self.left = 0;
            Ok(more.then(|| ChunkData::F32(vec![0.0])))
        }
        fn seek(&mut self, _: f64) -> Result<()> {
            self.left = 1;
            Ok(())
        }
    }

    #[test]
    fn the_source_is_closed_with_the_last_frame_1074() {
        for fails in [false, true] {
            let open = Arc::new(());
            let new = || -> Box<dyn Decoder> {
                Box::new(OneChunk {
                    _open: open.clone(),
                    left: 1,
                    fails,
                })
            };
            let mut decoder = UntilEnd::new(new(), || Ok(new()));
            for _ in 0..2 {
                assert!(matches!(decoder.next_chunk(1), Ok(Some(_))));
                assert_eq!(Arc::strong_count(&open), 2, "still playing");
                assert_eq!(decoder.next_chunk(1).is_err(), fails);
                assert_eq!(Arc::strong_count(&open), 1, "closed");
                assert!(matches!(decoder.next_chunk(1), Ok(None)));
                decoder.seek(0.0).unwrap(); // a jump back opens it again
            }
        }
    }

    #[test]
    fn a_source_that_does_not_open_again_says_it_1074() {
        let first = Box::new(OneChunk {
            _open: Arc::default(),
            left: 0,
            fails: false,
        });
        let mut decoder = UntilEnd::new(first, || Err(AurisError::other("gone")));
        assert!(matches!(decoder.next_chunk(1), Ok(None)));
        assert!(decoder.seek(0.0).is_err());
        assert!(matches!(decoder.next_chunk(1), Ok(None)));
    }

    /// ALAC and OGG refuse a jump to the very end of a file, WavPack one past
    /// the end of a file cut short, and stay where they were: at the start when
    /// just opened again.
    #[test]
    fn a_refused_jump_plays_nothing_1082() {
        struct Refuses(OneChunk);
        impl Decoder for Refuses {
            fn spec(&self) -> OutputSpec {
                unreachable!()
            }
            fn duration_secs(&self) -> Option<f64> {
                unreachable!()
            }
            fn meta(&self) -> &TrackMeta {
                unreachable!()
            }
            fn next_chunk(&mut self, max: usize) -> Result<Option<ChunkData>> {
                self.0.next_chunk(max)
            }
            fn seek(&mut self, _: f64) -> Result<()> {
                Err(AurisError::other("out of range"))
            }
        }
        let new = || -> Box<dyn Decoder> {
            Box::new(Refuses(OneChunk {
                _open: Arc::default(),
                left: 1,
                fails: false,
            }))
        };
        for read_first in [false, true] {
            let mut decoder = UntilEnd::new(new(), || Ok(new()));
            if read_first {
                while let Ok(Some(_)) = decoder.next_chunk(1) {}
            }
            assert!(decoder.seek(9.0).is_err());
            assert!(matches!(decoder.next_chunk(1), Ok(None)), "{read_first}");
        }
    }
}
