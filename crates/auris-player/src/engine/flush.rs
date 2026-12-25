//! Silences the sound the "Play here" page still holds when a command cuts it (#1061).

use super::*;

impl Engine {
    /// Runs a command, then flushes the browser if it cut the sound: new
    /// generation (stop, other track) or pause. A track that ends by itself
    /// never comes here, so the end the page holds is still heard.
    pub(super) fn run_command(&mut self, cmd: Command) {
        let before = self.generation.load(Ordering::SeqCst);
        let pause = matches!(cmd, Command::Pause);
        // flushes by itself: its new sound may leave before this function ends
        let seek = matches!(cmd, Command::Seek(_));
        self.handle_command(cmd);
        let paused = pause && lock::read(&self.state).status == PlayStatus::Paused;
        if paused || (!seek && self.generation.load(Ordering::SeqCst) != before) {
            self.flush_browser();
        }
    }

    pub(super) fn flush_browser(&self) {
        let _ = self.browser_tx.send(BrowserFrame::Flush);
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::preload_test_engine;
    use super::*;

    fn flushes(act: impl FnOnce(&mut Engine)) -> usize {
        let mut e = preload_test_engine("src://dead/next.flac");
        let mut rx = e.browser_tx.subscribe();
        act(&mut e);
        e.stop_playback();
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|f| matches!(f, BrowserFrame::Flush))
            .count()
    }

    #[test]
    fn a_seek_on_a_live_radio_is_ignored_and_does_not_flush_1061() {
        let live = |e: &mut Engine| lock::write(&e.state).is_live = true;
        assert_eq!(flushes(|e| e.run_command(Command::Seek(3.0))), 1);
        assert_eq!(
            flushes(|e| {
                live(e);
                e.run_command(Command::Seek(3.0));
            }),
            0
        );
        // the other commands cut a radio like a file
        for cmd in [Command::Stop, Command::Pause, Command::Next] {
            assert_eq!(
                flushes(|e| {
                    live(e);
                    e.run_command(cmd);
                }),
                1
            );
        }
    }

    /// What was received before the error is still to be heard, whether the
    /// engine stops on the track or skips it.
    #[test]
    fn a_source_error_does_not_flush_1061() {
        let now = std::time::Instant::now();
        assert_eq!(
            flushes(|e| {
                e.on_track_error("open: not found", now); // default: stops on it
                assert_eq!(lock::read(&e.state).status, PlayStatus::Stopped);
            }),
            0
        );
        assert_eq!(
            flushes(|e| {
                e.opened = true; // failed while playing: skips
                e.on_track_error("decode: cut", now);
                e.maybe_skip(now + Duration::from_secs(120));
                assert_eq!(lock::read(&e.state).queue_index, Some(1));
            }),
            0
        );
    }

    #[test]
    fn pausing_what_is_stopped_does_not_flush_1061() {
        let count = flushes(|e| {
            e.stop_playback(); // the end of the queue may still be heard
            e.run_command(Command::Pause);
        });
        assert_eq!(count, 0);
    }
}
