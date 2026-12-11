use dioxus_logger::tracing::Level;
use wasm_bindgen::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    dioxus_logger::init(Level::DEBUG).expect("failed to init logger");
}

#[wasm_bindgen]
pub async fn run_add_learning(url: String, date_override: String, use_ai_summary: bool) -> Result<(), String> {
    owls_ui::learning::run_add_learning(&url, &date_override, use_ai_summary).await
}

#[wasm_bindgen]
pub async fn run_focus_page_learning(
    tab_id: i32,
    document_id: String,
    url: String,
    date_override: String,
    summary_approved: bool,
) -> Result<(), String> {
    owls_ui::learning::run_focus_page_learning(tab_id, &document_id, &url, &date_override, summary_approved).await
}

#[wasm_bindgen]
pub async fn clear_history() -> Result<(), String> {
    owls_ui::storage::clear_history().await
}
