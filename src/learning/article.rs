use super::common::{
    compute_lix, extract_article, finish_add_learning, hf_api_token, lix_label,
    summarize_with_bart, transcript_stats, web_source, ArticleDoc, Source,
};
use crate::{browser, http, storage};
use chrono::{Local, NaiveDate};
use dioxus_logger::tracing;

// ── HTTP helpers ──────────────────────────────────────────────────────────────

/// Fetches the raw markup of `url` and reads the article out of it.
///
/// This is the cheap first attempt for a pasted URL: one request, no
/// rendering. It gets the whole article from any server-rendered page, which
/// is most of them. What it can't do is run the page's JS — so an SPA hands
/// back an empty shell, and a site that fingerprints clients hands back a bot
/// check. Both fail the extraction's word floor rather than passing off
/// boilerplate as content, which is what sends the caller to a real tab.
async fn fetch_and_extract(url: &str) -> Result<ArticleDoc, String> {
    let html = http::get(url, &[("Accept", "text/html,application/xhtml+xml")], 30_000)
        .await
        .map_err(|e| format!("Fetching the page failed: {e}"))?;
    tracing::debug!("[Article] Fetched {} chars of markup", html.len());
    extract_article(&html, url)
}

/// Falls back to the page's rendered text when the readability pass came up
/// empty. `text` is `document.body.innerText` — everything a sighted reader
/// would see, nav and footer included — so it's a blunter instrument than a
/// real extraction, and the returned warning says so. Still better than
/// failing outright when we're holding the content already.
fn article_from_rendered_text(page: &browser::PageDom, url: &str, reason: &str) -> Result<(ArticleDoc, String), String> {
    let body = page.text.trim().to_string();
    let words = body.split_whitespace().count();
    if words < 50 {
        return Err(reason.to_string());
    }

    let title = if page.title.trim().is_empty() { url.to_string() } else { page.title.trim().to_string() };
    Ok((
        ArticleDoc { title, body },
        format!("{reason} Used the page's visible text instead, so the word count includes navigation and footers."),
    ))
}

// ── Public handlers ──────────────────────────────────────────────────────────

/// Handles any non-YouTube/podcast/RSS/Vimeo URL — the "Add Learning" tab's
/// paste-a-URL path, where the user isn't already sitting on the page.
/// Fetches it, reads the article out of the markup, optionally summarises
/// with BART, computes LIX, then hands off to YourLearning.
///
/// A plain fetch can't run a page's JS, and some sites won't serve one at all
/// without a browser to look at. When that first attempt yields no article,
/// the URL is loaded in a background browser tab instead and read from its
/// rendered DOM — a real tab runs the page's scripts and clears the bot
/// checks a bare request can't, so it succeeds where the fetch didn't.
pub(crate) async fn run_article(url: &str, date_override: &str, use_ai_summary: bool) -> Result<(), String> {
    tracing::debug!("[Article] Fetching {url}");
    let (doc, warning, allow_summary) = match fetch_and_extract(url).await {
        Ok(doc) => (doc, None, use_ai_summary),
        Err(fetch_err) => {
            tracing::debug!("[Article] Plain fetch yielded no article ({fetch_err}) — loading it in a background tab");
            let page = browser::read_url_in_background_tab(url)
                .await
                .map_err(|e| format!("Could not extract this page's content: {fetch_err}; loading it in a tab also failed: {e}"))?;

            let (doc, warning) = match extract_article(&page.html, url) {
                Ok(doc) => (doc, None),
                Err(dom_err) => {
                    let (doc, warning) = article_from_rendered_text(&page, url, &dom_err)
                        .map_err(|e| format!("Could not extract this page's content: {e}"))?;
                    (doc, Some(warning))
                }
            };
            // The fallback can see signed-in text that wasn't in the pasted URL's response.
            let warning = if use_ai_summary {
                let message = "AI summary skipped for browser-loaded content. Open the page and use Add Page Learning to approve sharing its text.";
                Some(warning.map_or_else(|| message.to_string(), |warning| format!("{warning} {message}")))
            } else { warning };
            (doc, warning, false)
        }
    };

    let title = if doc.title.trim().is_empty() { url.to_string() } else { doc.title.trim().to_string() };
    finish_learning_entry(url, "Article", &title, &doc.body, date_override, allow_summary, warning)
        .await
}

/// Capture the document selected before the consent prompt, not the active tab now.
pub async fn run_focus_page(
    tab_id: i32,
    document_id: &str,
    url: &str,
    date_override: &str,
    summary_approved: bool,
) -> Result<(), String> {
    let source = web_source(url).ok_or("Can't read this page. Open a web page and try again.")?;
    let metadata_only = source != Source::Article;
    let page = browser::read_page_dom(tab_id, Some((document_id, url)), metadata_only).await?;
    if metadata_only {
        return super::run_add_learning(url, date_override, summary_approved).await;
    }

    let (doc, warning) = match extract_article(&page.html, url) {
        Ok(doc) => (doc, None),
        Err(dom_err) => {
            let (doc, warning) = article_from_rendered_text(&page, url, &dom_err)
                .map_err(|e| format!("Could not extract this page's content: {e}"))?;
            (doc, Some(warning))
        }
    };

    let title = if doc.title.trim().is_empty() { url } else { doc.title.trim() };
    tracing::debug!("[FocusPage] Extracted {} words", doc.body.split_whitespace().count());

    finish_learning_entry(url, "Page", title, &doc.body, date_override, summary_approved, warning).await
}

/// Shared tail end of both handlers above: computes LIX/reading time,
/// optionally summarises with BART, and prepares a YourLearning draft.
/// `extraction_warning` carries a diagnostic from whichever
/// readability step ran upstream (a page that yielded no article, thin
/// content, etc.) so it can be surfaced next to any summarisation warning
/// instead of being silently dropped.
async fn finish_learning_entry(
    url: &str,
    primary_label: &str,
    title: &str,
    body_text: &str,
    date_override: &str,
    use_ai_summary: bool,
    extraction_warning: Option<String>,
) -> Result<(), String> {
    tracing::debug!("[{primary_label}] Body text ({} bytes)", body_text.len());

    // ── Compute LIX / reading time (always, no token needed) ─────────────────
    let lix = compute_lix(body_text);
    let (words, _) = transcript_stats(body_text);

    // Duration for YourLearning = estimated reading time adjusted for difficulty.
    // Conservative: use the lower bound of each band's expected reading speed.
    let wpm = match lix.unwrap_or(35.0) as u32 {
        0..=24  => 150, // Very easy  — lower bound ~150 wpm
        25..=34 => 120, // Easy       — lower bound ~120 wpm
        35..=44 =>  90, // Medium     — lower bound  ~90 wpm
        45..=54 =>  70, // Difficult  — lower bound  ~70 wpm
        _       =>  50, // Very difficult — lower bound ~50 wpm
    };
    let total_read_secs = (words as u64 * 60 + (wpm - 1)) / wpm; // ceiling at wpm
    let total_read_mins = (total_read_secs + 59) / 60;           // ceiling to whole minutes
    let total_read_mins = total_read_mins.max(1);                 // at least 1 min
    let (hours, minutes) = (total_read_mins / 60, total_read_mins % 60);

    // ── Optionally summarise ─────────────────────────────────────────────────
    let mut hf_warning: Option<String> = None;
    let description = if use_ai_summary && hf_api_token().await.is_some() {
        let summary_result = summarize_with_bart(body_text).await;

        match summary_result {
            Ok(Some(s)) => s,
            Ok(None) => String::new(),
            Err(e) => { hf_warning = Some(e); String::new() }
        }
    } else {
        String::new()
    };

    // ── Analytics ────────────────────────────────────────────────────────────
    // Use the same adjusted reading time that was sent to YourLearning.
    let display_mins = total_read_mins;
    let warning = match (extraction_warning, hf_warning) {
        (Some(e), Some(h)) => Some(format!("{e}; {h}")),
        (Some(e), None) => Some(e),
        (None, Some(h)) => Some(h),
        (None, None) => None,
    };
    let analytics = Some(storage::AnalyticsInfo {
        primary_label: primary_label.to_string(),
        primary_value: format!("{words} words  |  ~{display_mins} min read (@ {wpm}wpm)"),
        lix: lix.map(|score| storage::LixScore { score, label: lix_label(score).to_string() }),
        warning,
    });

    // ── Date ─────────────────────────────────────────────────────────────────
    // Today, unless the user typed a date themselves. Pages report their own
    // dates too inconsistently to use: publishers split between showing the
    // publication date and the last-modified one, so whichever we picked
    // contradicted the date on screen often enough to be worse than no guess
    // at all. Today is also the honest answer for a field that records when
    // the learning happened, and the date box handles the rest.
    let today = if !date_override.trim().is_empty() {
        NaiveDate::parse_from_str(date_override.trim(), "%Y-%m-%d")
            .map(|d| d.format("%Y/%m/%d").to_string())
            .unwrap_or_else(|_| date_override.trim().to_string())
    } else {
        Local::now().format("%Y/%m/%d").to_string()
    };

    finish_add_learning(url, title, hours, minutes, &today, &description, analytics).await
}
