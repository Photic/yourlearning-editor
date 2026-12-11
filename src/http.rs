use js_sys::{Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = fetch)]
    fn fetch_impl(url: &str, init: &JsValue) -> js_sys::Promise;

    #[wasm_bindgen(js_namespace = AbortSignal, js_name = timeout)]
    fn abort_signal_timeout(ms: u32) -> JsValue;

}

pub async fn get(url: &str, headers: &[(&str, &str)], timeout_ms: u32) -> Result<String, String> {
    let response = request("GET", url, headers, None, timeout_ms).await?;
    if !response.ok() {
        return Err(format!("HTTP {}", response.status()));
    }
    response_text(response).await
}

/// Returns the HTTP status and body so a caller can distinguish a model cold start from an error.
pub async fn post_json(
    url: &str,
    headers: &[(&str, &str)],
    body: &serde_json::Value,
    timeout_ms: u32,
) -> Result<(u16, String), String> {
    let mut all_headers = vec![("Content-Type", "application/json")];
    all_headers.extend_from_slice(headers);
    let response = request("POST", url, &all_headers, Some(&body.to_string()), timeout_ms).await?;
    Ok((response.status(), response_text(response).await?))
}

async fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
    timeout_ms: u32,
) -> Result<web_sys::Response, String> {
    let init = Object::new();
    Reflect::set(&init, &"method".into(), &method.into()).map_err(|e| js_err(&e))?;
    Reflect::set(&init, &"signal".into(), &abort_signal_timeout(timeout_ms)).map_err(|e| js_err(&e))?;

    if !headers.is_empty() {
        let headers_obj = Object::new();
        for (key, value) in headers {
            Reflect::set(&headers_obj, &(*key).into(), &(*value).into()).map_err(|e| js_err(&e))?;
        }
        Reflect::set(&init, &"headers".into(), &headers_obj).map_err(|e| js_err(&e))?;
    }

    if let Some(b) = body {
        Reflect::set(&init, &"body".into(), &b.into()).map_err(|e| js_err(&e))?;
    }

    let response = wasm_bindgen_futures::JsFuture::from(fetch_impl(url, &init.into()))
        .await
        .map_err(|e| js_err(&e))?;
    Ok(response.unchecked_into())
}

async fn response_text(response: web_sys::Response) -> Result<String, String> {
    let text = wasm_bindgen_futures::JsFuture::from(response.text().map_err(|e| js_err(&e))?)
        .await
        .map_err(|e| js_err(&e))?;
    text.as_string().ok_or_else(|| "response body was not text".to_string())
}

fn js_err(value: &JsValue) -> String {
    value
        .as_string()
        .or_else(|| Reflect::get(value, &"message".into()).ok().and_then(|v| v.as_string()))
        .unwrap_or_else(|| "network request failed".to_string())
}
