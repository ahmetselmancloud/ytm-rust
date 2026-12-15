//! YouTube Music lyrics: lookup, parsing and disk cache.
//! Ported from our own lyrics feature for ytmdesktop (parse.ts / youtube.ts).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{fs, path::Path, sync::LazyLock, time::Duration};

const ANDROID_USER_AGENT: &str =
    "com.google.android.apps.youtube.music/8.09.50 (Linux; U; Android 13; en_US)";
const SONGS_ONLY_SEARCH_PARAMS: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
// A video and its song version are only treated as the same recording when their lengths are this close
const SAME_RECORDING_SECONDS: f64 = 3.0;
const CACHE_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Lyrics {
    Synced { lines: Vec<Line> },
    Plain { text: String },
    None,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub duration_seconds: f64,
}

pub fn get(track: &Track, cache_dir: &Path) -> Result<Lyrics, String> {
    // The id comes from the web page and becomes a file name
    let id = &track.video_id;
    if id.len() != 11 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("invalid video id".into());
    }

    let file = cache_dir.join(format!("{id}.json"));
    if let Some(cached) = read_cache(&file) {
        return Ok(cached);
    }

    let lyrics = fetch(track)?;
    if lyrics != Lyrics::None
        && let Ok(text) = serde_json::to_string(&lyrics)
    {
        // Best effort: without the cache the lyrics are only fetched again
        let _ = fs::create_dir_all(cache_dir).and_then(|_| fs::write(&file, text));
    }
    Ok(lyrics)
}

fn read_cache(file: &Path) -> Option<Lyrics> {
    let age = fs::metadata(file).ok()?.modified().ok()?.elapsed().unwrap_or_default();
    if age > CACHE_AGE {
        return None;
    }
    serde_json::from_str(&fs::read_to_string(file).ok()?).ok()
}

fn fetch(track: &Track) -> Result<Lyrics, String> {
    let direct = fetch_by_id(&track.video_id)?;
    if matches!(direct, Lyrics::Synced { .. }) {
        return Ok(direct);
    }
    // Music videos often only get untimed lyrics while the song version has timed ones
    Ok(find_synced_counterpart(track, &direct).unwrap_or(direct))
}

fn post(endpoint: &str, body: Value, header: (&str, &str)) -> Result<Value, String> {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier) // the Windows certificate store
            .build();
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .tls_config(tls)
            .build()
            .into()
    });
    AGENT
        .post(format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false"))
        .header(header.0, header.1)
        .send_json(body)
        .and_then(|mut response| response.body_mut().read_json())
        .map_err(|e| format!("{endpoint}: {e}"))
}

fn fetch_by_id(video_id: &str) -> Result<Lyrics, String> {
    let context = json!({ "client": {
        "clientName": "ANDROID_MUSIC", "clientVersion": "8.09.50",
        "androidSdkVersion": 33, "osName": "Android", "osVersion": "13"
    }});
    let agent = ("User-Agent", ANDROID_USER_AGENT);

    let next = post("next", json!({ "context": context, "videoId": video_id }), agent)?;
    let Some(browse_id) = find_lyrics_browse_id(&next) else {
        return Ok(Lyrics::None);
    };
    let browse = post("browse", json!({ "context": context, "browseId": browse_id }), agent)?;
    Ok(extract_lyrics(&browse))
}

fn find_synced_counterpart(track: &Track, direct: &Lyrics) -> Option<Lyrics> {
    if track.duration_seconds <= 0.0 {
        return None;
    }
    // Search only has to find the song version of a video, so the web client is enough
    let body = json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20260101.01.00" } },
        "query": format!("{} {}", track.title, track.artist).trim(),
        "params": SONGS_ONLY_SEARCH_PARAMS
    });
    let search = post("search", body, ("Origin", "https://music.youtube.com")).ok()?;

    for (id, duration) in pick_counterparts(&search, track).into_iter().take(3) {
        if let Ok(Lyrics::Synced { lines }) = fetch_by_id(&id) {
            return decide_counterpart(direct, lines, duration, track.duration_seconds);
        }
    }
    None
}

fn walk<'a>(node: &'a Value, visit: &mut impl FnMut(&'a Value)) {
    visit(node);
    match node {
        Value::Array(items) => items.iter().for_each(|child| walk(child, visit)),
        Value::Object(map) => map.values().for_each(|child| walk(child, visit)),
        _ => {}
    }
}

// Lyrics browse ids always start with MPLY, the tab title is localized
fn find_lyrics_browse_id(next: &Value) -> Option<String> {
    next.pointer("/contents/singleColumnMusicWatchNextResultsRenderer/tabbedRenderer/watchNextTabbedResultsRenderer/tabs")?
        .as_array()?
        .iter()
        .filter_map(|tab| tab.pointer("/tabRenderer/endpoint/browseEndpoint/browseId")?.as_str())
        .find(|id| id.starts_with("MPLY"))
        .map(String::from)
}

fn is_visible(text: &str) -> bool {
    text.chars().any(|c| !c.is_whitespace() && !matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}'))
}

fn extract_lyrics(browse: &Value) -> Lyrics {
    // Some responses carry the same list in more than one place, only one is used so lines are not doubled
    let mut timed: Option<&Vec<Value>> = None;
    let mut longest_text = "";
    walk(browse, &mut |node| {
        if timed.is_none() {
            timed = node["timedLyricsData"].as_array().filter(|list| !list.is_empty());
        }
        if let Some(text) = node["text"].as_str()
            && text.contains('\n')
            && text.len() > longest_text.len().max(20)
        {
            longest_text = text;
        }
    });

    if let Some(items) = timed {
        let millis = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
        // YouTube also puts untimed lyrics in timedLyricsData (no cueRange): as synced they would all start at 0
        let lines: Vec<Line> = items
            .iter()
            .filter_map(|item| {
                let start_ms = millis(&item["cueRange"]["startTimeMilliseconds"])?;
                let end_ms = millis(&item["cueRange"]["endTimeMilliseconds"]).unwrap_or(0);
                let text = item["lyricLine"].as_str().filter(|t| is_visible(t))?.to_string();
                Some(Line { start_ms, end_ms, text })
            })
            .collect();
        if !lines.is_empty() {
            return Lyrics::Synced { lines };
        }
        let text = items.iter().filter_map(|i| i["lyricLine"].as_str()).collect::<Vec<_>>().join("\n");
        if is_visible(&text) {
            return Lyrics::Plain { text: text.trim().to_string() };
        }
    }

    if longest_text.is_empty() {
        Lyrics::None
    } else {
        Lyrics::Plain { text: longest_text.to_string() }
    }
}

/// First `m:ss` or `h:mm:ss` in the text.
fn parse_duration_seconds(text: &str) -> Option<f64> {
    text.split(|c: char| !c.is_ascii_digit() && c != ':').find_map(|token| {
        let parts: Vec<&str> = token.split(':').collect();
        if !(2..=3).contains(&parts.len()) || parts[1..].iter().any(|p| p.len() != 2) {
            return None;
        }
        parts.iter().try_fold(0.0, |total, p| Some(total * 60.0 + f64::from(p.parse::<u32>().ok()?)))
    })
}

const FEATURING: [&str; 3] = ["feat.", "ft.", "featuring"];

/// Lower case letters and digits only, without "(feat. X)" parts, so titles can be compared.
fn normalize(value: &str) -> String {
    // Turkish dotless i: "KIZ" lower-cases to "kiz" but is also written "kız"
    let mut text = value.to_lowercase().replace('ı', "i");
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let Some(start) = FEATURING.iter().find_map(|f| text.find(&format!("{open}{f}"))) {
            let end = text[start..].find(close).map_or(text.len(), |i| start + i + close.len_utf8());
            text.replace_range(start..end, " ");
        }
    }
    for dash in ['-', '–', '—'] {
        let cut = text.match_indices(dash).map(|(i, _)| i).find(|i| {
            let rest = text[i + dash.len_utf8()..].trim_start();
            FEATURING.iter().any(|f| rest.strip_prefix(f).is_some_and(|r| r.starts_with(' ')))
        });
        if let Some(i) = cut {
            text.truncate(i);
        }
    }
    let kept: String = text.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Drops "(Official Video)", "[Lyrics]" and a trailing "ft. Someone" so a video title matches its song title.
fn comparable_title(title: &str) -> String {
    let mut depth = 0;
    let outside: String = title
        .chars()
        .filter_map(|c| match c {
            '(' | '[' => {
                depth += 1;
                Some(' ')
            }
            ')' | ']' => {
                depth = (depth - 1).max(0);
                Some(' ')
            }
            _ => (depth == 0).then_some(c),
        })
        .collect();
    let words: Vec<&str> = outside.split_whitespace().collect();
    let end = words
        .iter()
        .skip(1)
        .position(|w| matches!(w.to_lowercase().as_str(), "ft" | "ft." | "feat" | "feat." | "featuring"))
        .map_or(words.len(), |i| i + 1);
    normalize(&words[..end].join(" "))
}

/// Song versions (ATV) in a search response that are the same song as the video, closest length first.
/// The title must be the same (not just contained: "motive" sits inside "MOTIVE & JEFE - MANDALINA") and the artist
/// must overlap. A song is often shorter than its video, decide_counterpart() handles the length.
fn pick_counterparts(search: &Value, wanted: &Track) -> Vec<(String, f64)> {
    // Video titles are often "Artist - Song (Official Video)": the song part is what the song version is called
    let mut titles = vec![comparable_title(&wanted.title)];
    if let Some((_, song)) = wanted.title.rsplit_once(" - ") {
        titles.push(comparable_title(song));
    }
    let wanted_words = normalize(&format!("{} {}", wanted.artist, wanted.title));
    let wanted_words: Vec<&str> = wanted_words.split(' ').collect();

    let mut found: Vec<(String, f64)> = Vec::new();
    walk(search, &mut |node| {
        let item = &node["musicResponsiveListItemRenderer"];
        let watch = &item["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"];
        let kind = &watch["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"];
        let Some(id) = watch["videoId"].as_str() else { return };
        if id == wanted.video_id || kind != "MUSIC_VIDEO_TYPE_ATV" || found.iter().any(|f| f.0 == id) {
            return;
        }

        let columns: Vec<String> = item["flexColumns"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|column| {
                let runs = column["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array();
                runs.into_iter().flatten().filter_map(|run| run["text"].as_str()).collect()
            })
            .collect();
        let [title, details @ ..] = columns.as_slice() else { return };
        let title = comparable_title(title);
        let Some(duration) = parse_duration_seconds(&details.join(" ")) else { return };
        let artists = normalize(details[0].split('•').next().unwrap_or_default());

        let same_artist = artists.split(' ').any(|word| word.len() >= 3 && wanted_words.contains(&word));
        if !title.is_empty() && titles.contains(&title) && same_artist {
            found.push((id.to_string(), duration));
        }
    });

    let distance = |f: &(String, f64)| (f.1 - wanted.duration_seconds).abs();
    found.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
    found
}

/// Whether the timed lines are the same lyrics as an untimed text: borrowed timing is only safe for the same song.
fn same_lyrics(lines: &[Line], plain: &str) -> bool {
    let plain = normalize(plain);
    let checked: Vec<String> =
        lines.iter().map(|l| normalize(&l.text)).filter(|t| t.chars().count() >= 6).collect();
    let hits = checked.iter().filter(|text| plain.contains(*text)).count();
    !checked.is_empty() && hits * 10 >= checked.len() * 6
}

/// What to show when the song version of a video has timed lyrics. None keeps the video's own lyrics.
fn decide_counterpart(direct: &Lyrics, lines: Vec<Line>, song_seconds: f64, video_seconds: f64) -> Option<Lyrics> {
    if (song_seconds - video_seconds).abs() <= SAME_RECORDING_SECONDS {
        return Some(Lyrics::Synced { lines });
    }
    // Other length: the timing would drift. The video's own lyrics can belong to another song, then the song's are better
    if let Lyrics::Plain { text } = direct
        && same_lyrics(&lines, text)
    {
        return None;
    }
    Some(Lyrics::Plain { text: lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(text: &str, start: u64, end: u64) -> Value {
        json!({ "lyricLine": text, "cueRange": {
            "startTimeMilliseconds": start.to_string(), "endTimeMilliseconds": end.to_string() } })
    }

    fn line(text: &str, start_ms: u64, end_ms: u64) -> Line {
        Line { start_ms, end_ms, text: text.into() }
    }

    fn plain(text: &str) -> Lyrics {
        Lyrics::Plain { text: text.into() }
    }

    fn track(title: &str, artist: &str, duration_seconds: f64) -> Track {
        Track { video_id: "self".into(), title: title.into(), artist: artist.into(), duration_seconds }
    }

    fn item(id: &str, kind: &str, title: &str, details: &str) -> Value {
        let column = |t: &str| json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": t }] } } });
        json!({ "musicResponsiveListItemRenderer": {
            "overlay": { "musicItemThumbnailOverlayRenderer": { "content": { "musicPlayButtonRenderer": {
                "playNavigationEndpoint": { "watchEndpoint": { "videoId": id, "watchEndpointMusicSupportedConfigs": {
                    "watchEndpointMusicConfig": { "musicVideoType": format!("MUSIC_VIDEO_TYPE_{kind}") } } } } } } } },
            "flexColumns": [column(title), column(details)]
        }})
    }

    #[test]
    fn browse_id_is_found_whatever_the_tab_is_called() {
        let next = json!({ "contents": { "singleColumnMusicWatchNextResultsRenderer": { "tabbedRenderer": {
            "watchNextTabbedResultsRenderer": { "tabs": [
                { "tabRenderer": { "title": "Sıradaki" } },
                { "tabRenderer": { "title": "Şarkı Sözleri", "endpoint": { "browseEndpoint": { "browseId": "MPLYt_abc" } } } },
                { "tabRenderer": { "title": "Benzer", "endpoint": { "browseEndpoint": { "browseId": "MPTRt_abc" } } } }
            ] } } } } });
        assert_eq!(find_lyrics_browse_id(&next).as_deref(), Some("MPLYt_abc"));
        assert_eq!(find_lyrics_browse_id(&json!({})), None);
    }

    #[test]
    fn synced_lines_are_read_once_and_untimed_ones_dropped() {
        let list = json!([timed("a", 0, 1000), timed("b", 1000, 2500), { "lyricLine": "untimed" }, timed("\u{200B} ", 3000, 4000)]);
        let data = json!({ "x": { "timedLyricsData": list }, "y": { "z": { "timedLyricsData": list } } });
        assert_eq!(extract_lyrics(&data), Lyrics::Synced { lines: vec![line("a", 0, 1000), line("b", 1000, 2500)] });
    }

    #[test]
    fn lyrics_without_timing_are_plain() {
        assert_eq!(extract_lyrics(&json!({ "timedLyricsData": [{ "lyricLine": "one" }, { "lyricLine": "two" }] })), plain("one\ntwo"));
        let text = "A fairly long line of lyrics\nand a second line of lyrics";
        assert_eq!(extract_lyrics(&json!({ "description": { "runs": [{ "text": text }] } })), plain(text));
        assert_eq!(extract_lyrics(&json!({ "nothing": "here" })), Lyrics::None);
    }

    #[test]
    fn durations() {
        assert_eq!(parse_duration_seconds("2:46"), Some(166.0));
        assert_eq!(parse_duration_seconds("Fred again.. • USB • 3:05"), Some(185.0));
        assert_eq!(parse_duration_seconds("1:02:03"), Some(3723.0));
        assert_eq!(parse_duration_seconds("no time here"), None);
    }

    #[test]
    fn titles() {
        assert_eq!(comparable_title("Victory Lap (Official Video)"), "victory lap");
        assert_eq!(comparable_title("Song [Lyrics]"), "song");
        assert_eq!(normalize("KIZ"), normalize("kız"));
        assert_eq!(normalize("İstanbul (feat. X) - ft. Y"), "istanbul");
    }

    #[test]
    fn counterparts_are_the_same_song_closest_length_first() {
        let search = json!([
            item("tooLong", "ATV", "Victory Lap", "Fred again.. • USB • 5:45"),
            item("match1", "ATV", "Victory Lap", "Fred again.. • USB • 2:47"),
            item("video", "OMV", "Victory Lap", "Fred again.. • 2:46"),
            item("other", "ATV", "Another Song", "Someone • Album • 2:46"),
            item("self", "ATV", "Victory Lap", "Fred again.. • USB • 2:46")
        ]);
        let found = pick_counterparts(&search, &track("Victory Lap (Official Video)", "Fred again..", 166.0));
        assert_eq!(found, [("match1".to_string(), 167.0), ("tooLong".to_string(), 345.0)]);
    }

    #[test]
    fn a_short_title_inside_the_video_title_is_another_song() {
        let search = json!([
            item("someoneElse", "ATV", "Motive (feat. Xancasl)", "Ceniza Mala • Motive • 3:47"),
            item("realSong", "ATV", "MANDALINA", "Motive & Jefe • MANDALINA • 3:30")
        ]);
        let wanted = track("MOTIVE & JEFE - MANDALINA (Official Music Video)", "Motive", 224.0);
        assert_eq!(pick_counterparts(&search, &wanted), [("realSong".to_string(), 210.0)]);

        let search = json!([item("song", "ATV", "SICKO MODE", "Travis Scott, Drake • ASTROWORLD • 5:12")]);
        let wanted = track("Travis Scott - SICKO MODE (Official Video) ft. Drake", "Travis Scott", 313.0);
        assert_eq!(pick_counterparts(&search, &wanted), [("song".to_string(), 312.0)]);
    }

    #[test]
    fn borrowed_timing_needs_the_same_length() {
        let lines = vec![line("Lemme give you motive", 0, 1000), line("Something to keep you moving", 1000, 2000)];
        let text = "Lemme give you motive\nSomething to keep you moving";
        let synced = Lyrics::Synced { lines: lines.clone() };
        assert_eq!(decide_counterpart(&plain("anything"), lines.clone(), 210.0, 211.0), Some(synced));
        assert_eq!(decide_counterpart(&plain(text), lines.clone(), 210.0, 224.0), None);
        assert_eq!(decide_counterpart(&plain("Izmir Savana\nIstanbul Havana"), lines.clone(), 210.0, 224.0), Some(plain(text)));
        assert_eq!(decide_counterpart(&Lyrics::None, lines, 210.0, 224.0), Some(plain(text)));
        assert!(!same_lyrics(&[], text));
    }

    #[test]
    fn ids_cannot_escape_the_cache_folder() {
        let mut evil = track("a", "b", 1.0);
        evil.video_id = "../../evil1".into();
        assert!(get(&evil, Path::new("unused")).is_err());
    }

    #[test]
    fn cache_format_round_trips() {
        for lyrics in [Lyrics::Synced { lines: vec![line("a", 1, 2)] }, plain("x"), Lyrics::None] {
            assert_eq!(serde_json::from_str::<Lyrics>(&serde_json::to_string(&lyrics).unwrap()).unwrap(), lyrics);
        }
    }

    /// Talks to YouTube: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn live_lookup_returns_synced_lyrics() {
        let live = Track { video_id: "9HHRowEyy_4".into(), title: "kozzy (remix)".into(), artist: "Murda".into(), duration_seconds: 0.0 };
        let Lyrics::Synced { lines } = fetch(&live).unwrap() else { panic!("not synced") };
        println!("{} lines", lines.len());
    }
}
