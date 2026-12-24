//! RSS feed of a show: fetch and parse its episodes.

use axum::{Json, extract::Query};
use serde::Serialize;

use auris_core::AurisError;

use super::{pod_get, show_id};
use crate::ApiResult;

/// A podcast episode (RSS item).
#[derive(Debug, Clone, Serialize)]
pub struct PodcastEpisode {
    pub id: String,
    pub title: String,
    pub url: String,
    pub pub_date: String,
    pub duration_secs: Option<u64>,
    pub description: String,
    pub image: String,
    pub length_bytes: Option<u64>,
}

/// Full RSS feed of a show.
#[derive(Debug, Serialize)]
pub struct PodcastFeed {
    pub title: String,
    pub author: String,
    pub artwork: String,
    pub description: String,
    pub feed_url: String,
    pub episodes: Vec<PodcastEpisode>,
}

/// Parses an iTunes duration (`HH:MM:SS`, `MM:SS` or seconds) into seconds.
fn parse_duration(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    let mut secs = 0u64;
    for p in parts {
        secs = secs.checked_mul(60)?.checked_add(p.trim().parse().ok()?)?;
    }
    Some(secs)
}

/// `GET /api/podcasts/feed?url=…` — shows + episodes of an RSS/Atom feed.
pub async fn get_feed(
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Json<PodcastFeed>> {
    let url = q.get("url").cloned().unwrap_or_default();
    let url = url.trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AurisError::InvalidUri(format!("feed_url invalide : {url}")).into());
    }
    let body = pod_get(url.clone(), 300).await?;
    let feed = parse_feed(&url, &body)?;
    Ok(Json(feed))
}

fn parse_feed(feed_url: &str, body: &str) -> ApiResult<PodcastFeed> {
    let channel = rss::Channel::read_from(body.as_bytes()).map_err(|e| {
        AurisError::other(format!("RSS {}: {e}", auris_core::public_link(feed_url)))
    })?;
    let itunes_ch = channel.itunes_ext();
    let artwork = channel
        .image()
        .map(|i| i.url.clone())
        .or_else(|| itunes_ch.and_then(|x| x.image.clone()))
        .unwrap_or_default();
    let author = itunes_ch
        .and_then(|x| x.author.clone())
        .or_else(|| channel.managing_editor().map(|s| s.to_string()))
        .unwrap_or_default();
    let description = {
        let d = channel.description().trim();
        if d.is_empty() {
            itunes_ch
                .and_then(|x| x.summary.clone())
                .unwrap_or_default()
        } else {
            d.to_string()
        }
    };
    let episodes = channel
        .items()
        .iter()
        .filter_map(|it| {
            let enc = it.enclosure()?;
            let url = enc.url.trim().to_string();
            if url.is_empty() {
                return None;
            }
            let title = it
                .title()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| url.clone());
            let it_ext = it.itunes_ext();
            let duration_secs = it_ext
                .and_then(|x| x.duration.as_deref())
                .and_then(parse_duration)
                .or_else(|| enc.length.parse::<u64>().ok().filter(|_| false));
            let image = it_ext.and_then(|x| x.image.clone()).unwrap_or_default();
            let description = it
                .description()
                .map(|s| s.trim().to_string())
                .or_else(|| it_ext.and_then(|x| x.summary.clone()))
                .unwrap_or_default();
            Some(PodcastEpisode {
                id: show_id(&url),
                title,
                url,
                pub_date: it.pub_date().unwrap_or("").to_string(),
                duration_secs,
                description,
                image,
                length_bytes: enc.length.parse::<u64>().ok(),
            })
        })
        .collect();
    Ok(PodcastFeed {
        title: channel.title().trim().to_string(),
        author,
        artwork,
        description,
        feed_url: feed_url.to_string(),
        episodes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_duration_formats() {
        assert_eq!(parse_duration("3600"), Some(3600));
        assert_eq!(parse_duration("01:00:00"), Some(3600));
        assert_eq!(parse_duration("12:34"), Some(754));
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("abc"), None);
    }

    #[test]
    fn parse_feed_rss() {
        let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
  <channel>
    <title>Mon Podcast</title>
    <description>Un test</description>
    <image><url>https://example.com/cover.jpg</url></image>
    <itunes:author>Auteur</itunes:author>
    <item>
      <title>Épisode 1</title>
      <pubDate>Mon, 01 Jan 2026 10:00:00 GMT</pubDate>
      <description>Premier épisode</description>
      <enclosure url="https://example.com/ep1.mp3" length="123456" type="audio/mpeg"/>
      <itunes:duration>00:10:00</itunes:duration>
      <itunes:image href="https://example.com/ep1.jpg"/>
    </item>
    <item>
      <title>Épisode 2</title>
      <enclosure url="https://example.com/ep2.mp3" length="42" type="audio/mpeg"/>
    </item>
  </channel>
</rss>"##;
        let feed = parse_feed("https://example.com/feed.xml", xml)
            .unwrap_or_else(|_| panic!("parse_feed a echoue"));
        assert_eq!(feed.title, "Mon Podcast");
        assert_eq!(feed.author, "Auteur");
        assert_eq!(feed.artwork, "https://example.com/cover.jpg");
        assert_eq!(feed.episodes.len(), 2);
        assert_eq!(feed.episodes[0].title, "Épisode 1");
        assert_eq!(feed.episodes[0].url, "https://example.com/ep1.mp3");
        assert_eq!(feed.episodes[0].duration_secs, Some(600));
        assert_eq!(feed.episodes[0].image, "https://example.com/ep1.jpg");
        assert_eq!(feed.episodes[0].length_bytes, Some(123456));
        assert_eq!(feed.episodes[1].duration_secs, None);
    }
}
