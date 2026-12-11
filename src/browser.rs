use js_sys::{Array, Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["chrome", "tabs"], js_name = create)]
    fn tabs_create(properties: JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "tabs"], js_name = get)]
    fn tabs_get(tab_id: i32) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "tabs"], js_name = update)]
    fn tabs_update(tab_id: i32, properties: JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "tabs"], js_name = remove)]
    fn tabs_remove(tab_id: i32) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "storage", "session"], js_name = set)]
    fn session_set(items: JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "storage", "session"], js_name = remove)]
    fn session_remove(key: &str) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "scripting"], js_name = executeScript)]
    fn scripting_execute_script(injection: JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = ["chrome", "runtime"], js_name = sendMessage)]
    fn runtime_send_message(message: JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_name = setTimeout)]
    fn set_timeout(callback: &js_sys::Function, millis: i32) -> i32;
}

/// Resolves after `ms` milliseconds. Works in both window and service-worker
/// contexts since `setTimeout` is a bare global in both — unlike `gloo-timers`,
/// which is built around `window` and isn't meant to run in a service worker.
pub(crate) async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        set_timeout(&resolve, ms);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

// `chrome.scripting.executeScript`'s `func` field needs an actual JS Function
// *reference*. Building one from a string at runtime (`js_sys::Function::new_*`,
// which compiles to `new Function(source)`) is blocked by the extension's CSP
// (no `unsafe-eval`) — it's eval-adjacent even though the function only ever
// runs in the target tab. Declaring it here as `inline_js` instead compiles it
// as an ordinary top-level function baked into background_wasm.js at build
// time, so nothing gets evaluated from a string at runtime; `page_dom_extractor`
// just hands back a reference to that pre-existing function.
#[wasm_bindgen(inline_js = "
function __owlsExtractPageDom(expectedUrl, metadataOnly = false) {
    if (expectedUrl && location.href !== expectedUrl) return null;
    if (metadataOnly) return {};
    return {
        title: document.title || '',
        text: (document.body ? document.body.innerText : '') || '',
        html: (document.documentElement ? document.documentElement.outerHTML : '') || '',
    };
}
export function __owlsPageDomExtractor() { return __owlsExtractPageDom; }
")]
extern "C" {
    #[wasm_bindgen(js_name = __owlsPageDomExtractor)]
    fn page_dom_extractor() -> JsValue;
}

/// Store the draft for the new tab before it can load the form.
pub async fn open_prefilled_tab(url: &str, draft: JsValue) -> Result<(), String> {
    let blank = Object::new();
    Reflect::set(&blank, &"url".into(), &"about:blank".into()).map_err(|e| js_err(&e))?;
    Reflect::set(&blank, &"active".into(), &false.into()).map_err(|e| js_err(&e))?;
    let tab = wasm_bindgen_futures::JsFuture::from(tabs_create(blank.into()))
        .await
        .map_err(|e| js_err(&e))?;
    let id = Reflect::get(&tab, &"id".into())
        .ok()
        .and_then(|value| value.as_f64())
        .ok_or("Opened tab has no id.")? as i32;
    let key = format!("learning_draft:{id}");
    let result = async {
        let items = Object::new();
        Reflect::set(&items, &key.as_str().into(), &draft).map_err(|e| js_err(&e))?;
        wasm_bindgen_futures::JsFuture::from(session_set(items.into()))
            .await
            .map_err(|e| js_err(&e))?;
        let destination = Object::new();
        Reflect::set(&destination, &"url".into(), &url.into()).map_err(|e| js_err(&e))?;
        Reflect::set(&destination, &"active".into(), &true.into()).map_err(|e| js_err(&e))?;
        wasm_bindgen_futures::JsFuture::from(tabs_update(id, destination.into()))
            .await
            .map(|_| ())
            .map_err(|e| js_err(&e))
    }
    .await;
    if result.is_err() {
        let _ = wasm_bindgen_futures::JsFuture::from(session_remove(&key)).await;
        let _ = wasm_bindgen_futures::JsFuture::from(tabs_remove(id)).await;
    }
    result
}

/// Opens `url` in a background tab, waits for it to finish loading, reads its
/// rendered DOM, and closes the tab again.
///
/// A real browser tab runs the page's JS and clears bot checks that a
/// server-side fetch of the same URL can't, so this is the fallback for pages
/// no headless fetch can retrieve. The tab is created inactive so it doesn't
/// steal focus, and is always closed again — including when the read fails.
pub async fn read_url_in_background_tab(url: &str) -> Result<PageDom, String> {
    let properties = Object::new();
    Reflect::set(&properties, &"url".into(), &url.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&properties, &"active".into(), &false.into()).map_err(|e| js_err(&e))?;

    let tab = wasm_bindgen_futures::JsFuture::from(tabs_create(properties.into()))
        .await
        .map_err(|e| js_err(&e))?;
    let tab_id = Reflect::get(&tab, &"id".into())
        .ok()
        .and_then(|v| v.as_f64())
        .ok_or_else(|| "Opened tab has no id.".to_string())? as i32;

    let result = wait_for_tab_then_read(tab_id).await;

    let _ = wasm_bindgen_futures::JsFuture::from(tabs_remove(tab_id)).await;

    result
}

/// Polls `tab_id` until Chrome reports it fully loaded, then reads its DOM.
/// The extra settle time after `complete` covers client-rendered pages (and
/// bot-check interstitials that redirect themselves) which have loaded the
/// document but not yet painted the content worth reading.
async fn wait_for_tab_then_read(tab_id: i32) -> Result<PageDom, String> {
    const POLL_MS: i32 = 500;
    const MAX_POLLS: usize = 60; // 30s ceiling
    const SETTLE_MS: i32 = 2_000;

    for _ in 0..MAX_POLLS {
        sleep(POLL_MS).await;

        let tab = wasm_bindgen_futures::JsFuture::from(tabs_get(tab_id))
            .await
            .map_err(|e| js_err(&e))?;
        let status = Reflect::get(&tab, &"status".into())
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_default();

        if status == "complete" {
            sleep(SETTLE_MS).await;
            return read_page_dom(tab_id, None, false).await;
        }
    }

    Err("Timed out waiting for the page to load.".to_string())
}

#[cfg(feature = "local-ai")]
#[wasm_bindgen(module = "/extension/local-ai/bridge.js")]
extern "C" {
    #[wasm_bindgen(js_name = summarizeLocally)]
    fn summarize_locally_js(text: &str) -> js_sys::Promise;
}

#[cfg(feature = "local-ai")]
pub(crate) async fn summarize_locally(text: &str) -> Result<String, String> {
    let value = wasm_bindgen_futures::JsFuture::from(summarize_locally_js(text))
        .await
        .map_err(|error| js_err(&error))?;
    value.as_string().filter(|summary| !summary.trim().is_empty())
        .ok_or_else(|| "The local model did not return a summary.".to_string())
}

/// Hands the add-learning request off to the background service worker (via
/// `chrome.runtime.sendMessage`) so the work keeps running even if the popup
/// closes before it finishes, then awaits its result.
pub async fn run_add_learning_in_background(
    url: &str,
    date_override: &str,
    use_ai_summary: bool,
) -> Result<(), String> {
    let message = Object::new();
    Reflect::set(&message, &"type".into(), &"add_learning".into()).map_err(|e| js_err(&e))?;
    Reflect::set(&message, &"url".into(), &url.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&message, &"dateOverride".into(), &date_override.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&message, &"useAiSummary".into(), &use_ai_summary.into()).map_err(|e| js_err(&e))?;

    send_worker_message(message).await.map(|_| ())
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FocusPageTarget {
    pub tab_id: i32,
    pub document_id: String,
    pub url: String,
}

pub async fn focus_page_target() -> Result<FocusPageTarget, String> {
    let message = Object::new();
    Reflect::set(&message, &"type".into(), &"get_focus_page_target".into()).map_err(|e| js_err(&e))?;
    let response = send_worker_message(message).await?;
    let target = Reflect::get(&response, &"target".into()).map_err(|e| js_err(&e))?;
    serde_wasm_bindgen::from_value(target).map_err(|e| e.to_string())
}

pub async fn run_focus_page_learning_in_background(
    target: &FocusPageTarget,
    date_override: &str,
    summary_approved: bool,
) -> Result<(), String> {
    let message = Object::new();
    Reflect::set(&message, &"type".into(), &"add_focus_page_learning".into()).map_err(|e| js_err(&e))?;
    let target = serde_wasm_bindgen::to_value(target).map_err(|e| e.to_string())?;
    Reflect::set(&message, &"target".into(), &target).map_err(|e| js_err(&e))?;
    Reflect::set(&message, &"dateOverride".into(), &date_override.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&message, &"summaryApproved".into(), &summary_approved.into()).map_err(|e| js_err(&e))?;

    send_worker_message(message).await.map(|_| ())
}

pub async fn clear_history_in_background() -> Result<(), String> {
    let message = Object::new();
    Reflect::set(&message, &"type".into(), &"clear_history".into()).map_err(|e| js_err(&e))?;
    send_worker_message(message).await.map(|_| ())
}

async fn send_worker_message(message: Object) -> Result<JsValue, String> {
    let response = wasm_bindgen_futures::JsFuture::from(runtime_send_message(message.into()))
        .await
        .map_err(|e| js_err(&e))?;

    let ok = Reflect::get(&response, &"ok".into())
        .ok()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    if ok {
        Ok(response)
    } else {
        let text = Reflect::get(&response, &"message".into())
            .ok()
            .and_then(|v| v.as_string())
            .unwrap_or_else(|| "No response from background worker.".to_string());
        Err(text)
    }
}

/// The rendered content of a tab's page, as read directly from its live DOM.
pub struct PageDom {
    pub title: String,
    /// `document.body.innerText` — mirrors what a sighted user sees: no
    /// hidden/`display:none` text, script/style contents, or collapsed
    /// whitespace. The cheap, always-available extraction.
    pub text: String,
    /// `document.documentElement.outerHTML` — the raw markup, for callers
    /// that want to run it through a proper readability pass instead of
    /// settling for `text`.
    pub html: String,
}

/// Reads the chosen document, never a replacement loaded into the same tab.
pub async fn read_page_dom(
    tab_id: i32,
    source: Option<(&str, &str)>,
    metadata_only: bool,
) -> Result<PageDom, String> {
    let target = Object::new();
    Reflect::set(&target, &"tabId".into(), &tab_id.into()).map_err(|e| js_err(&e))?;

    let details = Object::new();
    if let Some((document_id, url)) = source {
        let ids = Array::of1(&document_id.into());
        Reflect::set(&target, &"documentIds".into(), &ids).map_err(|e| js_err(&e))?;
        let args = Array::of2(&url.into(), &metadata_only.into());
        Reflect::set(&details, &"args".into(), &args).map_err(|e| js_err(&e))?;
    }
    Reflect::set(&details, &"target".into(), &target.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&details, &"func".into(), &page_dom_extractor()).map_err(|e| js_err(&e))?;

    let result = wasm_bindgen_futures::JsFuture::from(scripting_execute_script(details.into()))
        .await
        .map_err(|e| js_err(&e))?;

    let results: Array = result.unchecked_into();
    let first = results.get(0);
    let payload = Reflect::get(&first, &"result".into()).unwrap_or(JsValue::UNDEFINED);
    if payload.is_null() || payload.is_undefined() {
        return Err("The page changed or could not be read. Try again from the page you want to add.".to_string());
    }
    let title = Reflect::get(&payload, &"title".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    let text = Reflect::get(&payload, &"text".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();
    let html = Reflect::get(&payload, &"html".into())
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_default();

    Ok(PageDom { title, text, html })
}

fn js_err(value: &JsValue) -> String {
    value
        .as_string()
        .or_else(|| Reflect::get(value, &"message".into()).ok().and_then(|v| v.as_string()))
        .unwrap_or_else(|| "Browser request failed.".to_string())
}
