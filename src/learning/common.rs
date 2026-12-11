use super::{apple_podcast, article, rss_podcast, spotify_podcast, vimeo, youtube};
use crate::{browser, http, storage};
use dioxus_logger::tracing;
use dom_smoothie::{Article, Config, Readability};

pub(crate) const YOURLEARNING_URL: &str = "https://yourlearning.ibm.com/add-learning";

// ── URL routing ───────────────────────────────────────────────────────────────

/// Detects which kind of learning a URL represents and dispatches to the
/// appropriate handler.  This is the single entry point the UI calls for
/// adding a learning — all URL routing lives here so individual handler
/// modules stay focused on their own media type.
pub async fn run_add_learning(url: &str, date_override: &str, use_ai_summary: bool) -> Result<(), String> {
    let url = url.trim();
    let Some(source) = web_source(url) else {
        return Err(
            "Please paste a full URL starting with https://\n\nSupported sources:\n  • YouTube       youtube.com/watch or youtu.be\n  • Apple Podcast podcasts.apple.com\n  • Spotify       open.spotify.com/episode\n  • Vimeo         vimeo.com\n  • RSS feed      .xml / .rss or known feed hosts\n  • Article       any other https:// page".to_string()
        );
    };

    match source {
        Source::YouTube => youtube::run_youtube_learning(url, date_override, use_ai_summary).await,
        Source::Apple => apple_podcast::run_apple_podcast(url, date_override, use_ai_summary).await,
        Source::Spotify => spotify_podcast::run_spotify_podcast(url, date_override, use_ai_summary).await,
        Source::Rss => rss_podcast::run_rss_podcast(url, date_override, use_ai_summary).await,
        Source::Vimeo => vimeo::run_vimeo(url, date_override, use_ai_summary).await,
        Source::Article => article::run_article(url, date_override, use_ai_summary).await,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Source {
    YouTube,
    Apple,
    Spotify,
    Rss,
    Vimeo,
    Article,
}

pub(crate) fn web_source(url: &str) -> Option<Source> {
    let url = web_sys::Url::new(url).ok()?;
    if !matches!(url.protocol().as_str(), "https:" | "http:") {
        return None;
    }
    Some(classify_source(url.hostname().trim_end_matches('.'), &url.pathname()))
}

fn classify_source(host: &str, path: &str) -> Source {
    match host {
        "youtube.com" | "www.youtube.com" | "m.youtube.com" if path == "/watch" => Source::YouTube,
        "youtu.be" if path.len() > 1 => Source::YouTube,
        "podcasts.apple.com" => Source::Apple,
        "open.spotify.com" if path.starts_with("/episode/") => Source::Spotify,
        "vimeo.com" | "www.vimeo.com" | "player.vimeo.com"
            if path.len() > 1 && !["/channels", "/groups", "/album"].iter().any(|p| path.starts_with(p)) => Source::Vimeo,
        _ if is_rss_feed(host, path) => Source::Rss,
        _ => Source::Article,
    }
}

fn is_rss_feed(host: &str, path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let feed_domains = [
        "feeds.simplecast.com",
        "feeds.buzzsprout.com",
        "feeds.transistor.fm",
        "feeds.soundcloud.com",
        "feeds.libsyn.com",
        "feeds.megaphone.fm",
        "feeds.acast.com",
        "feeds.captivate.fm",
        "feeds.podcastmirror.com",
        "rss.art19.com",
        "podcasts.files.bbci.co.uk",
    ];
    let feed_paths = [("anchor.fm", "/s/"), ("audioboom.com", "/channels/"), ("omny.fm", "/shows/"), ("pinecast.com", "/feed/")];
    feed_domains.contains(&host)
        || feed_paths.iter().any(|(domain, prefix)| host == *domain && path.starts_with(prefix))
        || path.split('/').any(|segment| matches!(segment, "feed" | "rss"))
        || path.ends_with(".xml")
        || path.ends_with(".rss")
}

#[cfg(test)]
mod source_tests {
    use super::*;

    #[test]
    fn routes_by_host_and_path() {
        assert!(matches!(classify_source("m.youtube.com", "/watch"), Source::YouTube));
        assert!(matches!(classify_source("open.spotify.com", "/episode/id"), Source::Spotify));
        assert!(matches!(classify_source("notes.example", "/notes/open.spotify.com/episode/id"), Source::Article));
        assert!(matches!(classify_source("notes.example", "/rss-research"), Source::Article));
        assert!(matches!(classify_source("notes.example", "/rss"), Source::Rss));
    }
}

// ── HF Inference API (bart-large-cnn) ────────────────────────────────────────

/// Returns the HuggingFace API token stored in extension settings.
pub(crate) async fn hf_api_token() -> Option<String> {
    storage::get_setting("HF_API_TOKEN")
        .await
        .ok()
        .flatten()
        .filter(|value| !value.is_empty())
}

/// Calls the Hugging Face Inference API to summarise `text` using
/// facebook/bart-large-cnn.
///
/// Returns:
/// - `Ok(None)`       — no HF token configured, summary skipped.
/// - `Ok(Some(text))` — summary produced successfully.
/// - `Err(msg)`       — token present but the request failed (network error,
///                      timeout, unexpected response). `msg` is for display.
pub(crate) async fn summarize_with_bart(text: &str) -> Result<Option<String>, String> {
    let token = match hf_api_token().await {
        Some(t) => t,
        None => {
            tracing::debug!("[HF] HF_API_TOKEN not set — skipping summary.");
            return Ok(None);
        }
    };

    // bart-large-cnn has a 1 024-token input limit; truncate conservatively.
    let input: String = text.chars().take(3000).collect();
    let auth_header = format!("Bearer {token}");

    let url = "https://router.huggingface.co/hf-inference/models/facebook/bart-large-cnn";
    let body = serde_json::json!({ "inputs": input });
    let request_error = |e| format!("AI summary skipped — Hugging Face request failed: {e}");
    let (status, raw) = http::post_json(url, &[("Authorization", &auth_header)], &body, 15_000)
        .await
        .map_err(request_error)?;
    if let Some(delay) = summary_retry_delay(status, &raw) {
        browser::sleep(delay).await;
        let (status, raw) = http::post_json(
            url,
            &[("Authorization", &auth_header), ("X-Wait-For-Model", "true")],
            &body,
            20_000,
        )
        .await
        .map_err(request_error)?;
        return parse_summary(status, &raw).map(Some);
    }
    parse_summary(status, &raw).map(Some)
}

fn summary_retry_delay(status: u16, raw: &str) -> Option<i32> {
    if status != 503 {
        return None;
    }
    let response: serde_json::Value = serde_json::from_str(raw).ok()?;
    let seconds = response.get("estimated_time")?.as_f64()?;
    Some((seconds.clamp(0.0, 10.0) * 1000.0) as i32)
}

fn parse_summary(status: u16, raw: &str) -> Result<String, String> {
    if !(200..300).contains(&status) {
        return Err(format!("AI summary skipped — Hugging Face returned HTTP {status}."));
    }
    let summary: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    summary[0]["summary_text"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "AI summary skipped — Hugging Face did not return a summary.".to_string())
}

#[cfg(test)]
mod summary_tests {
    use super::{parse_summary, summary_retry_delay};

    #[test]
    fn reads_unicode_summary_and_reports_failed_responses() {
        let summary = format!("{}é", "a".repeat(181));
        let raw = serde_json::json!([{ "summary_text": summary }]).to_string();
        assert_eq!(parse_summary(200, &raw).unwrap(), summary);
        assert!(parse_summary(401, "{}").unwrap_err().contains("401"));
        assert!(parse_summary(200, "[]").is_err());
    }

    #[test]
    fn only_retries_a_reported_cold_start() {
        assert_eq!(summary_retry_delay(401, r#"{"error":"Invalid token"}"#), None);
        assert_eq!(summary_retry_delay(503, r#"{"error":"Loading","estimated_time":30}"#), Some(10_000));
    }
}

// ── Transcript analytics ──────────────────────────────────────────────────────

/// Computes the LIX (Läsbarhetsindex) readability score for `text`.
///
/// Formula:  LIX = (words / sentences) + ((long_words * 100) / words)
/// where a "long word" is any word with more than 6 characters.
///
/// Returns `None` if the text has no words or no sentence-ending punctuation.
pub(crate) fn compute_lix(text: &str) -> Option<f64> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let word_count = words.len();
    if word_count == 0 {
        return None;
    }

    let long_word_count = words
        .iter()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() > 6)
        .count();

    // Count sentences by sentence-ending punctuation (.  !  ?)
    let sentence_count = text
        .chars()
        .filter(|&c| c == '.' || c == '!' || c == '?')
        .count()
        .max(1); // avoid division by zero for texts without punctuation

    let lix = (word_count as f64 / sentence_count as f64)
        + (long_word_count as f64 * 100.0 / word_count as f64);
    Some(lix)
}

/// Returns word count and estimated reading time (at 150 wpm, typical for audio/lectures).
pub(crate) fn transcript_stats(text: &str) -> (usize, usize) {
    let words = text.split_whitespace().count();
    let minutes = (words + 149) / 150; // ceiling division
    (words, minutes)
}

/// Human-readable LIX band label.
pub(crate) fn lix_label(lix: f64) -> &'static str {
    match lix as u32 {
        0..=24 => "Very easy",
        25..=34 => "Easy",
        35..=44 => "Medium",
        45..=54 => "Difficult",
        _ => "Very difficult",
    }
}

pub(crate) fn split_duration(secs: u64) -> (u64, u64) {
    (secs / 3600, (secs % 3600) / 60)
}

pub(crate) fn iso_date(value: &str) -> Option<String> {
    let date = chrono::NaiveDate::parse_from_str(value.get(..10)?, "%Y-%m-%d").ok()?;
    Some(date.format("%Y/%m/%d").to_string())
}

// Some sources embed their JSON inside larger HTML or JavaScript documents.
pub(crate) fn embedded_json_string(text: &str, key: &str) -> Option<String> {
    let field = format!("\"{key}\"");
    text.match_indices(&field).find_map(|(start, _)| {
        let value = text[start + field.len()..].trim_start().strip_prefix(':')?;
        serde_json::Deserializer::from_str(value).into_iter::<String>().next()?.ok()
    })
}

#[cfg(test)]
mod metadata_tests {
    use super::*;

    #[test]
    fn handles_short_and_non_ascii_dates() {
        assert_eq!(iso_date("2026-07-10T18:29:00Z").as_deref(), Some("2026/07/10"));
        assert_eq!(iso_date("2026"), None);
        assert_eq!(iso_date("2026-07-éé"), None);
    }
}

// ── Article extraction ────────────────────────────────────────────────────────

/// The shortest body worth treating as a real extraction. Below this, what
/// came back is boilerplate — a bot-check interstitial, a consent wall, or a
/// page whose content never rendered — not an article.
const MIN_ARTICLE_WORDS: usize = 50;

/// A readable article recovered from a page's markup.
pub(crate) struct ArticleDoc {
    pub title: String,
    pub body: String,
}

/// Extracts the readable article out of `html` with a local readability pass
/// — the same scoring approach as Firefox's Reader View, run inside the
/// extension. Nothing is fetched and nothing is sent anywhere: `url` only
/// resolves relative links while the document is scored.
///
/// Returns `Err` when the markup yields no article at all, or a body too thin
/// to be one, so the caller can fall back to a source that does have the
/// content.
pub(crate) fn extract_article(html: &str, url: &str) -> Result<ArticleDoc, String> {
    let mut readability = Readability::new(html, Some(url), Some(Config::default()))
        .map_err(|e| format!("Could not parse the page's markup: {e}"))?;
    let article: Article = readability
        .parse()
        .map_err(|e| format!("No readable article found on the page: {e}"))?;

    let body = article.text_content.trim().to_string();
    let words = body.split_whitespace().count();
    if words < MIN_ARTICLE_WORDS {
        return Err(format!("The page yielded only {words} words of readable text."));
    }

    Ok(ArticleDoc { title: article.title.trim().to_string(), body })
}

/// Builds the analytics block for a plain "Description" body of text — the
/// shape shared by all the podcast handlers (Apple, Spotify, RSS, Vimeo).
/// Returns `None` for empty text; YouTube and articles build their own
/// (different primary label, and articles always report even without LIX).
pub(crate) fn build_description_analytics(text: &str, warning: Option<String>) -> Option<storage::AnalyticsInfo> {
    if text.trim().is_empty() {
        return None;
    }
    let (words, read_mins) = transcript_stats(text);
    let lix = compute_lix(text);
    Some(storage::AnalyticsInfo {
        primary_label: "Description".to_string(),
        primary_value: format!("{words} words  |  ~{read_mins} min read"),
        lix: lix.map(|score| storage::LixScore { score, label: lix_label(score).to_string() }),
        warning,
    })
}

// ── Helpers shared with other controllers ─────────────────────────────────────

/// Opens a tab with its own draft and records it in local history.
pub(crate) async fn finish_add_learning(
    url: &str,
    title: &str,
    hours: u64,
    minutes: u64,
    today: &str,
    description: &str,
    analytics: Option<storage::AnalyticsInfo>,
) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Could not find a title for this source. Check the URL and try again.".to_string());
    }
    let payload = serde_json::json!({
        "title": title,
        "url": url,
        "description": description,
        "today": today,
        "hours": hours,
        "minutes": minutes,
        "isVideo": matches!(web_source(url), Some(Source::YouTube | Source::Vimeo)),
    });
    let draft = serde::Serialize::serialize(&payload, &serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| e.to_string())?;

    browser::open_prefilled_tab(YOURLEARNING_URL, draft)
        .await
        .map_err(|e| format!("Could not open a YourLearning draft: {e}"))?;

    storage::add_history(url, title, hours, minutes, today, analytics)
        .await
        .map_err(|e| format!("YourLearning draft opened, but local history could not be saved: {e}"))
}
