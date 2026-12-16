mod blocks;
mod composer;
mod cootje;
mod disclosure;
pub mod editor;
mod images;
mod job_cards;
mod markdown;
mod memo;
mod panel;
mod pickers;
mod queue;
mod requests;
mod rows;
pub(super) mod slash_commands;
pub(in crate::ui) mod spinner;
mod sticky_dock;
mod todos;
mod tool_runs;
mod tools;
mod transcript;
pub(in crate::ui) mod usage;
mod welcome;

pub(super) use blocks::block;
#[cfg(all(test, feature = "runtime-qa"))]
pub(in crate::ui) use cootje::portrait_bounds;
pub(in crate::ui) use cootje::{RAIN_SETTING, Rain, RainKnob};
pub(in crate::ui) const CORNER_COOTJE_SETTING: &str = "conversation_corner_cootje";

pub(in crate::ui) fn corner_cootje_enabled(state: &crate::app::AppState) -> bool {
    state
        .snapshot
        .settings
        .get(CORNER_COOTJE_SETTING)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}
pub(in crate::ui) use images::{IMAGE_PREVIEW_CONTEXT, ImagePreview, ImageZoom};
pub(super) use markdown::file_references;
pub use markdown::{Markdown, markdown_text};
pub(super) use panel::render;
pub(super) use pickers::{EffortPicker, ModelPicker, PermissionModePicker};
pub(super) use transcript::{TranscriptView, estimate_unmeasured_rows};
pub use welcome::welcome;

use gpui_kit::{
    component::{ActiveTheme, h_flex},
    *,
};

fn content_column() -> Div {
    div().w_full().max_w(rems(60.)).px_3()
}

fn inset(content: impl IntoElement) -> AnyElement {
    h_flex()
        .w_full()
        .justify_center()
        .child(content_column().child(content))
        .into_any_element()
}

fn mono(cx: &App) -> Div {
    div()
        .min_w_0()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(cx.theme().mono_font_size)
        .whitespace_normal()
}

#[cfg(all(test, feature = "runtime-qa"))]
mod status_row_tests;
