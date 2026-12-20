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
        let exclude: Vec<Rect> = ctx
            .data(|data| data.get_temp::<(u64, Vec<Rect>)>(egui::Id::unique(EXCLUDE)))
            .filter(|(pass, _)| *pass == ctx.cumulative_pass_nr())
            .map(|(_, rects)| rects)
            .unwrap_or_default();
        live.capture_layer(
            ctx,
            &render_state,
            layer,
            clear,
            egui_glass::LiveBackdropQuality::Performance,
            &exclude,
        );
    }
}

/// Turns the background of every popup open this frame (menus, the device
/// picker, toasts) into glass. Each is drawn by fastframe or egui as an
/// opaque rect filling its area, the first shape in its layer; that rect,
/// shadow kept, becomes a glass panel of the same shape. Call after
/// everything is drawn, and after the page was captured.
pub(super) fn glaze_popups(ctx: &egui::Context, palette: &crate::theme::Palette) {
    let dark = palette.dark;
    if render_state(ctx).is_none() {
        return;
    }
    let layers: Vec<egui::LayerId> = ctx.memory(|memory| {
        memory
            .areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|layer| layer.order == egui::Order::Foreground)
            .collect()
    });
    for layer in layers {
        let Some(area) = ctx.memory(|memory| memory.area_rect(layer.id)) else {
            continue;
        };
        // Found under egui's lock, built outside it: making the glass reads
        // the context, which waits for that lock.
        let found = ctx.graphics(|graphics| {
            let list = graphics.get(layer)?;
            let first = list.all_entries().next()?;
            background(&first.shape, area)
        });
        let Some((rect, radius)) = found else {
            continue;
        };
        let glass =
            egui_glass::glass_shape_in(ctx, rect, &panel_style(dark, palette.overlay, radius));
        ctx.graphics_mut(|graphics| {
            if let Some(list) = graphics.get_mut(layer) {
                list.mutate_shape(egui::layers::ShapeIdx(0), |clipped| {
                    replace_background(&mut clipped.shape, area, glass);
                });
            }
        });
    }
}

/// Whether `rect` is a popup's opaque background filling `area`.
fn is_background(rect: &egui::epaint::RectShape, area: Rect) -> bool {
    rect.fill.a() == 255
        && (rect.rect.min - area.min).length() < 3.0
        && (rect.rect.max - area.max).length() < 3.0
}

/// The rect and corner radius of the opaque background filling `area` in
/// `shape`, if it has one (a dialog's dimmed backdrop does not).
fn background(shape: &egui::Shape, area: Rect) -> Option<(Rect, f32)> {
    match shape {
        egui::Shape::Rect(rect) if is_background(rect, area) => {
            Some((rect.rect, f32::from(rect.corner_radius.nw)))
        }
        egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| background(shape, area)),
        _ => None,
    }
}

/// Puts `glass` in place of the background [`background`] found; the
/// shadow beside it stays.
fn replace_background(shape: &mut egui::Shape, area: Rect, glass: egui::Shape) -> bool {
    match shape {
        egui::Shape::Rect(rect) if is_background(rect, area) => {
            *shape = glass;
            true
        }
        egui::Shape::Vec(shapes) => {
            for shape in shapes.iter_mut() {
                if replace_background(shape, area, glass.clone()) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

/// Glass panels painted in the page's own layer this frame, whose content
/// the capture leaves out.
const EXCLUDE: &str = "glass-exclude";
/// The slot under everything in the page's layer that the page's wash fills.
const UNDERLAY: &str = "glass-underlay";

/// Leaves what is painted inside `rect` this frame out of the capture: a
/// glass panel in the page's own layer would refract its own content.
pub(super) fn exclude_from_capture(ctx: &egui::Context, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| {
        let entry = data.get_temp_mut_or_default::<(u64, Vec<Rect>)>(egui::Id::unique(EXCLUDE));
        if entry.0 != pass {
            *entry = (pass, Vec::new());
        }
        entry.1.push(rect);
    });
}

/// Paints the window's colour under the whole window, and keeps a slot above
/// it for the page's wash ([`set_underlay`]), so both run under the glass
/// sidebar as well as the page. Call before anything else is painted.
pub(super) fn paint_underlay(ui: &Ui, window: egui::Color32) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0.0, window);
    let slot = ui.painter().add(egui::Shape::Noop);
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx()
        .data_mut(|data| data.insert_temp(egui::Id::unique(UNDERLAY), (pass, slot)));
}

/// Puts `shape` in this frame's underlay slot. False when there is none, and
/// the caller paints it itself.
pub(super) fn set_underlay(ui: &Ui, shape: egui::Shape) -> bool {
    let slot: Option<(u64, egui::layers::ShapeIdx)> = ui
        .ctx()
        .data(|data| data.get_temp(egui::Id::unique(UNDERLAY)));
    match slot.filter(|(pass, _)| *pass == ui.ctx().cumulative_pass_nr()) {
        Some((_, idx)) => {
            ui.ctx().layer_painter(ui.layer_id()).set(idx, shape);
            true
        }
        None => false,
    }
}

/// Whether this frame paints the underlay: the page's background then runs
/// under the glass sidebar.
pub(super) fn has_underlay(ctx: &egui::Context) -> bool {
    let slot: Option<(u64, egui::layers::ShapeIdx)> =
        ctx.data(|data| data.get_temp(egui::Id::unique(UNDERLAY)));
    slot.is_some_and(|(pass, _)| pass == ctx.cumulative_pass_nr())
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
pub(super) fn paint_bar(ui: &mut Ui, bar: Rect, dark: bool, fill: egui::Color32, solid: bool) {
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
    if solid {
        ui.painter().rect_filled(bar, 0.0, fill);
    }
    paint_panel(ui, bar.shrink2(INSET), dark, fill, CORNER_RADIUS);
}

/// How much of a glass panel is the theme's own colour for it; the rest is
/// the page behind it. Enough that the theme's text colours read on any
/// cover, light or dark.
const THEME_TINT: f32 = 0.78;

/// The glass every floating panel wears: the player bar, the top bar, the
/// panels and the popups.
///
/// `base` is the colour the surface has without glass (the theme's panel or
/// popup colour, or the bar's colour from the album art). The glass is that
/// colour, with the page behind showing through, so a custom theme looks
/// like itself: no black or white wash, and no dimming, on top of it.
pub(super) fn panel_style(
    dark: bool,
    base: egui::Color32,
    corner_radius: f32,
) -> egui_glass::GlassStyle {
    let [r, g, b, _] = base.to_srgba_unmultiplied();
    let rim = if dark {
        egui_glass::GlassStyle::panel_dark()
    } else {
        egui_glass::GlassStyle::panel()
    };
    egui_glass::GlassStyle {
        tint: egui::Color32::from_rgba_unmultiplied(r, g, b, (THEME_TINT * 255.0) as u8),
        brightness: 1.0,
        saturation: 1.0,
        ..rim
    }
    .with_corner_radius(corner_radius)
}

/// Paints a glass panel of colour `base` filling `rect`. Whatever is drawn
/// after it in the same layer shows on top.
pub(super) fn paint_panel(
    ui: &Ui,
    rect: Rect,
    dark: bool,
    base: egui::Color32,
    corner_radius: f32,
) {
    egui_glass::paint_glass(ui, rect, &panel_style(dark, base, corner_radius));
}

/// Insets of a glass side panel from its panel's edges: the same gap from the
/// window's edge as the player bar's, and a narrow one on the page's side.
const SIDE_INSET_OUTER: f32 = 10.0;
const SIDE_INSET_INNER: f32 = 4.0;
const SIDE_INSET_TOP: f32 = 8.0;
const SIDE_CORNER_RADIUS: f32 = 22.0;

/// The extra margin a glass side panel's content needs on its (left, right)
/// so it stays inside the glass; nothing without glass.
pub(super) fn side_margins(ctx: &egui::Context, on_left: bool) -> (i8, i8) {
    if !has_underlay(ctx) {
        return (0, 0);
    }
    let (outer, inner) = (SIDE_INSET_OUTER as i8, SIDE_INSET_INNER as i8);
    if on_left {
        (outer, inner)
    } else {
        (inner, outer)
    }
}

/// Paints a side panel's glass, in the panel's colour, inset from its edges
/// and ending above the floating player bar. Call first in the panel's Ui.
pub(super) fn paint_side_panel(ui: &Ui, palette: &crate::theme::Palette, on_left: bool) {
    if !has_underlay(ui.ctx()) {
        return;
    }
    // The panel's own rect: its Ui is clipped to it.
    let panel = ui.clip_rect();
    let (left, right) = if on_left {
        (SIDE_INSET_OUTER, SIDE_INSET_INNER)
    } else {
        (SIDE_INSET_INNER, SIDE_INSET_OUTER)
    };
    let room = super::player_bar::floating_room(ui.ctx());
    let rect = Rect::from_min_max(
        egui::pos2(panel.left() + left, panel.top() + SIDE_INSET_TOP),
        egui::pos2(panel.right() - right, panel.bottom() - room),
    );
    paint_panel(ui, rect, palette.dark, palette.panel, SIDE_CORNER_RADIUS);
}

/// The fill a side panel's frame has: none under glass, which paints it.
pub(super) fn side_fill(ctx: &egui::Context, palette: &crate::theme::Palette) -> egui::Color32 {
    if has_underlay(ctx) {
        egui::Color32::TRANSPARENT
    } else {
        palette.panel
    }
}

/// Leaves a glass side panel's content out of the capture, so its glass
/// does not refract it. Call with the panel's rect once it is shown.
pub(super) fn finish_side_panel(ctx: &egui::Context, rect: Rect) {
    if has_underlay(ctx) {
        exclude_from_capture(ctx, rect);
    }
}
