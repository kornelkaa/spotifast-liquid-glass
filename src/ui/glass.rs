//! The Liquid Glass prototype, behind the `glass` feature: the player bar
//! becomes a glass panel over a blurred copy of the playing cover.
//!
//! Glass comes from egui_glass, which draws through egui-wgpu. egui paints in
//! one pass, so a shader cannot read what is below it in the same frame: each
//! frame, what the page has painted is drawn a second time off screen
//! ([`capture_page`]), and the floating bar refracts that, so the page shows
//! through it as it scrolls. Where no capture was made (the bar in its own
//! strip), the glass refracts the playing cover's softened copy instead.
//! When the window opened with glow, the bar is drawn as before.

use eframe::egui_wgpu::RenderState;
use egui::{Rect, Ui, vec2};

use crate::app::App;

/// Where the window's wgpu render state is kept, in egui's memory.
const RENDER_STATE: &str = "glass-render-state";
/// Where the live backdrop is kept, in egui's memory.
const LIVE: &str = "glass-live-backdrop";
/// The cover URI uploaded as the current backdrop.
const BACKDROP_URI: &str = "glass-backdrop-uri";
/// The glass panel's inset from the bar's edges, and its corner radius.
const INSET: egui::Vec2 = vec2(10.0, 8.0);
const CORNER_RADIUS: f32 = 22.0;

/// Sets up glass for a window that opened with wgpu. Called once, before
/// the first frame.
pub fn install(ctx: &egui::Context, render_state: &RenderState) {
    // eframe's wgpu renderer draws without MSAA by default.
    egui_glass::init(render_state, 1);
    // Made before any backdrop is uploaded, as egui_glass asks.
    let live = egui_glass::LiveBackdrop::new(render_state, None);
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::unique(RENDER_STATE), render_state.clone());
        data.insert_temp(egui::Id::unique(LIVE), live);
    });
}

/// Makes what has been painted on `layer` so far this frame (the page, the
/// sidebar and the side panels) the backdrop of the glass drawn after it.
/// Nothing is laid out again: the shapes already painted are drawn once more
/// off screen, at half resolution, which the glass's blur hides.
pub(super) fn capture_page(ctx: &egui::Context, layer: egui::LayerId, clear: egui::Color32) {
    let Some(render_state) = render_state(ctx) else {
        return;
    };
    let live: Option<egui_glass::LiveBackdrop> =
        ctx.data(|data| data.get_temp(egui::Id::unique(LIVE)));
    if let Some(live) = live {
        live.capture_layer(
            ctx,
            &render_state,
            layer,
            clear,
            egui_glass::LiveBackdropQuality::Performance,
        );
    }
}

fn render_state(ctx: &egui::Context) -> Option<RenderState> {
    ctx.data(|data| data.get_temp(egui::Id::unique(RENDER_STATE)))
}

/// Returns whether the player bar can draw as glass this frame: whenever the
/// window draws with wgpu. Keeps the playing cover uploaded as the backdrop
/// for glass that has no capture of the page behind it.
pub(super) fn bar_backdrop(app: &mut App, ctx: &egui::Context) -> bool {
    let Some(render_state) = render_state(ctx) else {
        return false;
    };
    let Some(uri) = app
        .now_playing()
        .and_then(|now| now.art_small.or(now.art_url))
    else {
        return true;
    };
    let art = app.backend.art().clone();
    let Some(image) = app.softened_covers.image(ctx, &art, &uri) else {
        return true;
    };
    let id = egui::Id::unique(BACKDROP_URI);
    let uploaded: Option<String> = ctx.data(|data| data.get_temp(id));
    if uploaded.as_deref() != Some(uri.as_str()) {
        // Replacing the backdrop frees the previous cover's texture.
        egui_glass::set_backdrop(ctx, &render_state, &image);
        ctx.data_mut(|data| data.insert_temp(id, uri));
    }
    true
}

/// Paints a glass panel floating in `bar`, filled with the blurred cover.
/// The visualizer and the controls are drawn on top afterwards.
pub(super) fn paint_bar(ui: &mut Ui, bar: Rect, dark: bool, fill: Option<egui::Color32>) {
    // Glass samples the cover from its own texture, through the mapping
    // show_backdrop records, so the cover need not be visible on screen:
    // it shows only through the glass. Recorded with nothing drawn, so the
    // page (floating) or the bar's colour (`fill`) is what surrounds it.
    // The cover fills the bar's width, centred, as show_backdrop places it.
    // A capture of the page, when one was made this frame, takes its place.
    if let Some(size) = egui_glass::backdrop_size(ui.ctx()) {
        let scale = (bar.width() / size.x).max(bar.height() / size.y);
        let cover = Rect::from_center_size(bar.center(), size * scale);
        egui_glass::show_backdrop_mapped(ui, cover, Rect::NOTHING, egui::Color32::TRANSPARENT);
    }
    if let Some(fill) = fill {
        ui.painter().rect_filled(bar, 0.0, fill);
    }
    // egui_glass's panels assume a backdrop near the theme's own page colour.
    // A cover can be anything: a bright one under dark glass left white text
    // on mid grey. These tints hold the panel near the theme's colour, so the
    // bar's text keeps its contrast, and let the cover through as colour.
    let style = if dark {
        egui_glass::GlassStyle {
            tint: egui::Color32::from_rgba_unmultiplied(0, 0, 0, 150),
            brightness: 0.55,
            ..egui_glass::GlassStyle::panel_dark()
        }
    } else {
        egui_glass::GlassStyle {
            tint: egui::Color32::from_rgba_unmultiplied(255, 255, 255, 170),
            brightness: 1.0,
            ..egui_glass::GlassStyle::panel()
        }
    }
    .with_corner_radius(CORNER_RADIUS);
    egui_glass::paint_glass(ui, bar.shrink2(INSET), &style);
}
