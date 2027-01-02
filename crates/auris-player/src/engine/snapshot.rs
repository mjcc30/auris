//! The player state as clients see it: the engine's own state plus what is
//! read at publication time. Every way out (REST, `publish`, position clock)
//! goes through [`snapshot`], so no client sees a field another one misses.

use std::sync::RwLock;

use auris_core::PlayerState;

use super::{ResolvedLookup, lock};

/// Copy of the state with the ICY title of a live stream (#672) and the copy
/// actually played for a Spotify (#833) or Deezer (#1217) track. The lookup
/// answers at once for any other title, cheap enough for the 500 ms clock.
pub(super) fn snapshot(
    state: &RwLock<PlayerState>,
    resolved_lookup: &RwLock<Option<ResolvedLookup>>,
) -> PlayerState {
    let mut st = lock::read(state).clone();
    let Some(uri) = st.current.as_ref().map(|c| c.uri.clone()) else {
        return st;
    };
    if st.is_live {
        st.set_stream_title(auris_sources::radio_title(&uri));
    }
    let f = lock::read(resolved_lookup).clone();
    if let Some(f) = f {
        st.resolved = f(&uri);
    }
    st
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use auris_core::{ResolvedOrigin, ResolvedSource, Track, WsEvent};

    use super::super::{lock, tests::preload_test_engine};

    /// Local web radio: one audio block, then `title` as ICY metadata. The
    /// connection stays open until the client leaves, as a station does.
    fn icy_station(title: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/live", listener.local_addr().unwrap());
        let mut meta = format!("StreamTitle='{title}';").into_bytes();
        meta.resize(meta.len().div_ceil(16) * 16, 0);
        std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf);
            let mut out = b"HTTP/1.1 200 OK\r\nicy-metaint: 32\r\n\r\n".to_vec();
            out.extend([0u8; 32]);
            out.push((meta.len() / 16) as u8);
            out.extend(meta);
            sock.write_all(&out).unwrap();
            let _ = sock.read(&mut buf);
        });
        url
    }

    /// Whatever the address: the lookup decides which titles have copies.
    #[test]
    fn a_deezer_title_carries_its_copy_1217() {
        let engine = preload_test_engine("src://local/next.wav");
        *lock::write(&engine.resolved_lookup) = Some(Arc::new(|uri: &str| {
            (uri == "src://dz/track/1").then(|| ResolvedSource {
                uri: "src://yt/video/full".into(),
                source_id: "yt".into(),
                source_name: "YouTube".into(),
                origin: ResolvedOrigin::Search,
            })
        }));
        lock::write(&engine.state).current =
            Some(Track::new("src://dz/track/1".into(), "dz".into()));
        let mut events = engine.events.subscribe();
        engine.publish();
        let WsEvent::State(st) = events.try_recv().unwrap() else {
            panic!("not a state")
        };
        let copy = st.resolved.as_ref().expect("no copy");
        assert_eq!(copy.uri, "src://yt/video/full");
    }

    #[test]
    fn published_event_carries_the_icy_title_672() {
        let engine = preload_test_engine("src://local/next.wav");
        let url = icy_station("Daft Punk - One More Time");
        let _stream = auris_sources::open_live(&url).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while auris_sources::radio_title(&url).is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        {
            let mut st = lock::write(&engine.state);
            st.is_live = true;
            st.current = Some(Track::new(url, "radio".into()));
        }
        let mut events = engine.events.subscribe();
        engine.publish();
        let WsEvent::State(st) = events.try_recv().unwrap() else {
            panic!("not a state")
        };
        assert_eq!(
            st.stream_title.as_deref(),
            Some("Daft Punk - One More Time")
        );
        let track = st.stream_track.as_ref().unwrap();
        assert_eq!(
            (track.artist.as_str(), track.title.as_str()),
            ("Daft Punk", "One More Time")
        );
    }
}
