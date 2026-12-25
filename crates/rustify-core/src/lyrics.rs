//! Spotify color-lyrics (time-synced lyrics) loader.

use crate::client::ApiClient;
use crate::error::SpotifyError;
use rustify_proto::endpoints::SPCLIENT_BASE;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use quick_xml::events::Event;
use quick_xml::{Reader, XmlVersion};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LyricLine {
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub words: String,
    pub syllables: Vec<Syllable>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Syllable {
    /// Byte offset in LyricLine::words, matching the text shaper.
    pub start: usize,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

// Reject incomplete timing data as a unit: an incorrect character count
// would shift every subsequent highlight, especially for non-ASCII text.
fn parse_syllables(
    line: &Value,
    words: &str,
    from: u64,
    until: Option<u64>,
) -> Option<Vec<Syllable>> {
    let parts = line.get("syllables")?.as_array()?;
    let mut cues = Vec::with_capacity(parts.len());
    let mut chars = words.chars();
    let mut last = from;
    for (index, part) in parts.iter().enumerate() {
        let start_ms = number(part.get("startTimeMs")?)?;
        if start_ms < last
            || (index > 0 && start_ms == last)
            || until.is_some_and(|t| start_ms >= t)
        {
            return None;
        }
        let end_ms = part
            .get("endTimeMs")
            .and_then(number)
            .filter(|&t| t > start_ms);
        let count = usize::try_from(number(part.get("numChars")?)?).ok()?;
        let start = words.len() - chars.as_str().len();
        chars.nth(count.checked_sub(1)?)?;
        cues.push(Syllable {
            start,
            start_ms,
            end_ms,
        });
        last = start_ms;
    }
    chars.as_str().trim().is_empty().then_some(cues)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Lyrics {
    pub sync_type: String,
    pub lines: Vec<LyricLine>,
    pub provider: Option<String>,
    pub provider_display_name: Option<String>,
    pub language: Option<String>,
    pub is_rtl: bool,
}

fn xml_name(name: &[u8]) -> &[u8] {
    name.rsplit(|b| *b == b':').next().unwrap_or(name)
}

fn push_openlyrics_line(lines: &mut Vec<LyricLine>, text: &mut String) {
    let words = text.trim().to_owned();
    text.clear();
    if !words.is_empty() {
        lines.push(LyricLine {
            words,
            ..Default::default()
        });
    }
}

/// Parse an OpenLyrics 0.6–0.9 XML song into the plain-line lyrics model.
/// Chords and comments are presentation metadata and are intentionally omitted.
pub fn parse_openlyrics(bytes: &[u8]) -> Option<Lyrics> {
    if bytes.len() > 128 * 1024 || !bytes.windows(5).any(|w| w == b"<song") {
        return None;
    }
    let mut reader = Reader::from_reader(bytes);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut lines = Vec::new();
    let mut text = String::new();
    let mut in_lyrics = false;
    let mut in_lines = false;
    let mut ignored = 0usize;
    let mut language = None;
    let mut root_seen = false;
    loop {
        match reader.read_event_into(&mut buf).ok()? {
            Event::Start(event) => {
                let qname = event.name();
                let name = xml_name(qname.as_ref());
                match name {
                    b"song" if !root_seen => {
                        root_seen = true;
                        language = event
                            .attributes()
                            .flatten()
                            .find(|a| xml_name(a.key.as_ref()) == b"lang")
                            .and_then(|a| {
                                a.decoded_and_normalized_value(
                                    XmlVersion::Implicit1_0,
                                    reader.decoder(),
                                )
                                    .ok()
                                    .map(|v| v.into_owned())
                            });
                    }
                    b"lyrics" => in_lyrics = true,
                    b"lines" if in_lyrics => {
                        in_lines = true;
                        text.clear();
                    }
                    b"br" if in_lines && ignored == 0 => {
                        push_openlyrics_line(&mut lines, &mut text);
                    }
                    b"comment" | b"chord" if in_lines => ignored += 1,
                    _ => (),
                }
            }
            Event::Empty(event) => {
                let qname = event.name();
                let name = xml_name(qname.as_ref());
                if name == b"br" && in_lines && ignored == 0 {
                    push_openlyrics_line(&mut lines, &mut text);
                }
            }
            Event::Text(event) if in_lines && ignored == 0 => {
                let decoded = event.decode().ok()?;
                text.push_str(&quick_xml::escape::unescape(&decoded).ok()?);
            }
            Event::CData(event) if in_lines && ignored == 0 => {
                text.push_str(&String::from_utf8_lossy(event.as_ref()));
            }
            Event::End(event) => {
                let qname = event.name();
                let name = xml_name(qname.as_ref());
                match name {
                    b"lines" if in_lines => {
                        push_openlyrics_line(&mut lines, &mut text);
                        in_lines = false;
                    }
                    b"comment" | b"chord" if ignored > 0 => ignored -= 1,
                    b"lyrics" => in_lyrics = false,
                    _ => (),
                }
            }
            Event::Eof => break,
            _ => (),
        }
        buf.clear();
    }
    (root_seen && !lines.is_empty()).then_some(Lyrics {
        sync_type: "UNSYNCED".into(),
        lines,
        provider: Some("openlyrics".into()),
        provider_display_name: Some("OpenLyrics".into()),
        language,
        ..Default::default()
    })
}

pub fn parse_lyrics(v: &Value) -> Option<Lyrics> {
    let l = v.get("lyrics")?;
    let sync_type = l
        .get("syncType")
        .and_then(|s| s.as_str())
        .unwrap_or("UNSYNCED")
        .to_string();
    let mut lines = Vec::new();
    if let Some(arr) = l.get("lines").and_then(|x| x.as_array()) {
        for line in arr {
            let words = line
                .get("words")
                .and_then(|w| w.as_str())
                .unwrap_or("")
                .to_string();
            let start_ms = line.get("startTimeMs").and_then(number).unwrap_or(0);
            let end_ms = line
                .get("endTimeMs")
                .and_then(number)
                .filter(|&x| x > start_ms);
            lines.push(LyricLine {
                start_ms,
                end_ms,
                syllables: parse_syllables(line, &words, start_ms, end_ms).unwrap_or_default(),
                words,
            });
        }
    }
    Some(Lyrics {
        sync_type,
        lines,
        provider: l.get("provider").and_then(|x| x.as_str()).map(String::from),
        provider_display_name: l
            .get("providerDisplayName")
            .and_then(|x| x.as_str())
            .map(String::from),
        language: l.get("language").and_then(|x| x.as_str()).map(String::from),
        is_rtl: l
            .get("isRtlLanguage")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
    })
}

/// Loads time-synced lyrics for a track URI (`spotify:track:<id>`).
pub async fn load_lyrics(api: &ApiClient, track_uri: &str) -> Result<Lyrics, SpotifyError> {
    let id = track_uri
        .strip_prefix("spotify:track:")
        .unwrap_or(track_uri);
    let url = format!(
        "{SPCLIENT_BASE}/color-lyrics/v2/track/{id}?format=json&vocalRemoval=false&market=from_token"
    );
    let v = api.get_json(&url).await?;
    parse_lyrics(&v).ok_or_else(|| SpotifyError::Status {
        status: 200,
        body: "lyrics response has no `lyrics` field".into(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_local_openlyrics() {
        let xml = br#"<song xml:lang="en"><lyrics><verse name="v1"><lines><chord name="G"/>First <comment>note</comment>line<br/>Second line</lines></verse></lyrics></song>"#;
        let lyrics = super::parse_openlyrics(xml).unwrap();
        assert_eq!(lyrics.sync_type, "UNSYNCED");
        assert_eq!(lyrics.language.as_deref(), Some("en"));
        assert_eq!(lyrics.lines.iter().map(|l| l.words.as_str()).collect::<Vec<_>>(), ["First line", "Second line"]);
    }
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_synced_lyrics() {
        let v = json!({"lyrics": {
            "syncType": "LINE_SYNCED",
            "provider": "musixmatch",
            "providerDisplayName": "Musixmatch",
            "language": "en",
            "isRtlLanguage": false,
            "lines": [
                {"startTimeMs": "1000", "words": "Hello", "endTimeMs": "0"},
                {"startTimeMs": "2500", "words": "World", "endTimeMs": "4000"}
            ]
        }});
        let l = parse_lyrics(&v).unwrap();
        assert_eq!(l.sync_type, "LINE_SYNCED");
        assert_eq!(l.lines.len(), 2);
        assert_eq!(l.lines[0].start_ms, 1000);
        assert_eq!(l.lines[0].end_ms, None);
        assert_eq!(l.lines[1].words, "World");
        assert_eq!(l.lines[1].end_ms, Some(4000));
        assert_eq!(l.provider.as_deref(), Some("musixmatch"));
    }

    #[test]
    fn syllable_offsets_are_utf8_and_bad_cues_fall_back_to_lines() {
        let mut line = json!({"syllables": [
            {"startTimeMs":"1000", "numChars":2},
            {"startTimeMs":1300, "numChars":"2", "endTimeMs":1700}
        ]});
        let parts = parse_syllables(&line, "тест", 1000, None).unwrap();
        assert_eq!(parts[1].start, "те".len());
        assert_eq!(parts[1].end_ms, Some(1700));
        assert!(parse_syllables(&line, "тесто", 1000, None).is_none());
        line["syllables"][1]["startTimeMs"] = json!(999);
        assert!(parse_syllables(&line, "тест", 1000, None).is_none());
    }

    #[test]
    fn missing_lyrics_field_returns_none() {
        assert!(parse_lyrics(&json!({"error": "not found"})).is_none());
    }
}
