use super::common::{build_description_analytics, embedded_json_string, finish_add_learning, hf_api_token, iso_date, split_duration, summarize_with_bart};
use crate::http;
use chrono::{Local, NaiveDate};
use dioxus_logger::tracing;

// ── URL helpers ───────────────────────────────────────────────────────────────

/// Extracts the bare episode ID from a parsed Spotify URL path.
fn parse_episode_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/episode/")?.trim_end_matches('/');
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some(id)
}

// ── HTTP helpers ──────────────────────────────────────────────────────────────

async fn http_get(url: &str) -> Option<String> {
    http::get(
        url,
        &[("User-Agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")],
        15_000,
    )
    .await
    .ok()
}

// ── Metadata extraction ───────────────────────────────────────────────────────

struct SpotifyEpisodeMeta {
    title: String,
    show_name: String,
    duration_ms: u64,
    release_date: String, // ISO 8601: "2026-07-10T18:29:00Z"
    description: String,
}

struct JinaMeta {
    title: Option<String>,
    description: Option<String>,
}

/// Fetches title and episode description from Jina's reader.
///
/// Jina returns a Markdown document structured as:
///   Title: <episode title> - <show name>
///   ...
///   ## Episode Description
///   <description text>
///   [See all episodes](...)
///   <more description text>
///   Apr 1          ← first date line = start of next episode listing
///   ...
///
/// We extract the `Title:` line and all text under `## Episode Description`
/// up to (but not including) the first date line.
///
/// Important: do NOT send a browser User-Agent — Jina forwards it to Spotify,
/// which then returns a 403. Use Jina's default (no User-Agent header).
async fn fetch_via_jina(episode_url: &str) -> Option<JinaMeta> {
    let jina_url = format!("https://r.jina.ai/{episode_url}");
    tracing::debug!("[Spotify] Calling Jina: {jina_url}");
    let body = http::get(&jina_url, &[], 30_000).await.ok()?;
    tracing::debug!("[Spotify] Jina response length: {} chars", body.len());

    // ── Title: first line that starts with "Title: " ──────────────────────────
    let title = body.lines()
        .find(|l| l.starts_with("Title: "))
        .map(|l| l["Title: ".len()..].trim().to_string())
        .filter(|s| !s.is_empty());

    // ── Description: text after "## Episode Description" up to first date line ─
    let section_marker = "## Episode Description";
    let description = body.split(section_marker).nth(1).map(|after_header| {
        after_header
            .lines()
            .take_while(|line| {
                // Date lines look like "Apr 1", "Jun 30", "Jan 27", etc.
                let parts: Vec<&str> = line.split_whitespace().collect();
                !matches!(parts.as_slice(),
                    [month, ..] if matches!(*month,
                        "Jan" | "Feb" | "Mar" | "Apr" | "May" | "Jun" |
                        "Jul" | "Aug" | "Sep" | "Oct" | "Nov" | "Dec"
                    )
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    })
    .filter(|s| !s.is_empty());

    tracing::debug!("[Spotify] Jina title: {title:?}");
    tracing::debug!("[Spotify] Jina description ({} chars): {:?}",
        description.as_deref().unwrap_or("").len(),
        description.as_deref().unwrap_or("").chars().take(120).collect::<String>());

    Some(JinaMeta { title, description })
}

/// Pulls episode metadata from two unauthenticated sources:
///
/// 1. `__NEXT_DATA__` JSON inside `open.spotify.com/embed/episode/{id}`:
///    provides duration_ms, releaseDate, subtitle (show name).
///
/// 2. JSON-LD `<script type="application/ld+json">` inside `open.spotify.com/episode/{id}`:
///    provides description, datePublished, and episode name.
///
/// 3. Jina reader (`r.jina.ai`) as a fallback for the description when the
///    above sources return an empty or missing description.
async fn fetch_episode_meta(episode_id: &str) -> Option<SpotifyEpisodeMeta> {
    let embed_url = format!("https://open.spotify.com/embed/episode/{episode_id}");
    let page_url = format!("https://open.spotify.com/episode/{episode_id}");

    let (embed_html, page_html) = futures_util::future::join(http_get(&embed_url), http_get(&page_url)).await;

    // ── Parse __NEXT_DATA__ from the embed page ───────────────────────────────
    let (title_from_embed, show_name, duration_ms, release_date) =
        parse_next_data(embed_html.as_deref().unwrap_or(""));

    // ── Parse JSON-LD from the episode page ───────────────────────────────────
    let (title_from_ld, description, date_from_ld) = parse_json_ld(page_html.as_deref().unwrap_or(""));

    let release_date = release_date.or(date_from_ld).unwrap_or_default();

    // ── Fall back to Jina for title and/or description when needed ────────────
    // A corrupted title contains "__" (CSS class name leaked from __NEXT_DATA__).
    let usable_title = |t: &String| !t.trim().is_empty() && !t.contains("__");
    let title_from_ld = title_from_ld.filter(usable_title);
    let title_from_embed = title_from_embed.filter(usable_title);
    let need_jina = description.as_deref().is_none_or(|d| d.trim().is_empty())
        || (title_from_ld.is_none() && title_from_embed.is_none());

    let jina = if need_jina {
        tracing::debug!("[Spotify] Falling back to Jina for missing/corrupt metadata…");
        let episode_url = format!("https://open.spotify.com/episode/{episode_id}");
        fetch_via_jina(&episode_url).await
    } else {
        None
    };

    // Jina's title already includes the show name.
    let (title, using_jina_title) = if let Some(t) = title_from_ld.or(title_from_embed) {
        (t, false)
    } else {
        (jina.as_ref()?.title.clone().filter(usable_title)?, true)
    };
    let show_name = if using_jina_title { String::new() } else { show_name.filter(usable_title).unwrap_or_default() };

    let description = description
        .filter(|d| !d.trim().is_empty())
        .or_else(|| jina.and_then(|j| j.description))
        .unwrap_or_default();

    Some(SpotifyEpisodeMeta { title, show_name, duration_ms, release_date, description })
}

/// Extracts (title, show_name, duration_ms, release_date_iso) from the
/// `__NEXT_DATA__` JSON block embedded in Spotify's embed page.
fn parse_next_data(html: &str) -> (Option<String>, Option<String>, u64, Option<String>) {
    let marker = "\"duration\":";
    if !html.contains(marker) {
        return (None, None, 0, None);
    }

    // Extract the value after "duration":
    let duration_ms = html.split("\"duration\":").nth(1)
        .and_then(|s| s.split([',', '}']).next())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0);

    let show_name = embedded_json_string(html, "subtitle");
    let title = embedded_json_string(html, "name");
    let date = embedded_json_string(html, "isoString");

    (title, show_name, duration_ms, date)
}

/// Extracts (title, description, datePublished) from the JSON-LD block in the
/// episode page HTML.
fn parse_json_ld(html: &str) -> (Option<String>, Option<String>, Option<String>) {
    let data = html.split_once("<script type=\"application/ld+json\">")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .and_then(|(json, _)| serde_json::from_str::<serde_json::Value>(json).ok());
    let Some(data) = data else {
        return (None, None, None);
    };
    let field = |key: &str| data[key].as_str().map(str::to_string);
    (field("name"), field("description"), field("datePublished"))
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Truncates a description to 1000 characters at a word boundary and appends `…`.
fn truncate_description(s: &str) -> String {
    // Leave room for the ellipsis.
    let cut = s.char_indices()
        .nth(999)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    let trimmed = s[..cut].trim_end();
    let end = trimmed.rfind(' ').unwrap_or(trimmed.len());
    format!("{}…", trimmed[..end].trim_end())
}

// ── Public handler ────────────────────────────────────────────────────────────

/// Handles a Spotify episode URL (`open.spotify.com/episode/…`).
///
/// Fetches metadata from the embed page and episode page (both unauthenticated),
/// then follows the same pattern as the Apple and RSS podcast handlers.
pub(crate) async fn run_spotify_podcast(url: &str, date_override: &str, use_ai_summary: bool) -> Result<(), String> {
    tracing::debug!("[Spotify] Fetching metadata for {url}");

    let source = web_sys::Url::new(url).map_err(|_| "Invalid Spotify URL.")?;
    let path = source.pathname();
    let episode_id = parse_episode_id(&path).ok_or("Could not extract episode ID from the Spotify URL.")?;

    let meta = fetch_episode_meta(episode_id)
        .await
        .ok_or_else(|| "Failed to fetch metadata from Spotify.".to_string())?;

    let title = if meta.show_name.is_empty() {
        meta.title.clone()
    } else {
        format!("{}: {}", meta.show_name, meta.title)
    };

    tracing::debug!("[Spotify] Title: {title:?}");
    tracing::debug!("[Spotify] Duration: {} ms, Date: {:?}", meta.duration_ms, meta.release_date);

    let (hours, minutes) = split_duration(meta.duration_ms / 1000);

    let date = if !date_override.trim().is_empty() {
        NaiveDate::parse_from_str(date_override.trim(), "%Y-%m-%d")
            .map(|d| d.format("%Y/%m/%d").to_string())
            .unwrap_or_else(|_| date_override.trim().to_string())
    } else {
        iso_date(&meta.release_date).unwrap_or_else(|| Local::now().format("%Y/%m/%d").to_string())
    };

    let mut hf_warning: Option<String> = None;
    let description = if meta.description.chars().count() > 1000 {
        if use_ai_summary && hf_api_token().await.is_some() {
            let summary_result = summarize_with_bart(&meta.description).await;
            tracing::debug!("[Spotify] Summary: {summary_result:?}");
            match summary_result {
                Ok(Some(s)) => s,
                Ok(None) => truncate_description(&meta.description),
                Err(e) => { hf_warning = Some(e); truncate_description(&meta.description) }
            }
        } else {
            truncate_description(&meta.description)
        }
    } else {
        meta.description.clone()
    };

    let analytics = build_description_analytics(&meta.description, hf_warning);

    let url = format!("https://open.spotify.com/episode/{episode_id}");
    finish_add_learning(&url, &title, hours, minutes, &date, &description, analytics).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_escaped_episode_metadata() {
        let html = r#"<script type="application/ld+json">{"name":"Elif's \"İstanbul\"","description":"One \u0026 two"}</script>"#;
        let (title, description, _) = parse_json_ld(html);
        assert_eq!(title.as_deref(), Some("Elif's \"İstanbul\""));
        assert_eq!(description.as_deref(), Some("One & two"));
    }
}
