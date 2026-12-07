use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Stroke, StrokeKind, UiBuilder,
};

pub fn colors(ui: &egui::Ui) -> Palette {
    theme::palette(ui.visuals().dark_mode)
}

/// True on normal clicks and when a trackpad press drifts slightly (> 6 px)
/// but is still released inside the toolbar button's hit rect.
pub fn toolbar_clicked(response: &egui::Response) -> bool {
    response.clicked()
        || (response.drag_stopped_by(egui::PointerButton::Primary)
            && response
                .ctx
                .pointer_latest_pos()
                .is_some_and(|pos| response.rect.contains(pos)))
}

fn toolbar_button_interact(ui: &mut egui::Ui, size: f32) -> (Rect, egui::Response) {
    let (rect, slot) = ui.allocate_exact_size(egui::vec2(size, size), Sense::hover());
    // Expand vertically inside the 44/52 pt toolbar so clicks near the top or
    // bottom of a glyph still hit the button instead of `toolbar-chrome`, and
    // sense `click_and_drag` so the drag background underneath never steals clicks.
    let hit_rect = rect.expand2(egui::vec2(4.0, 8.0));
    let response = ui
        .interact(hit_rect, slot.id.with("btn"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    (rect, response)
}

fn show_toolbar_tooltip(response: egui::Response, tip: &str) -> egui::Response {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    if !egui::Popup::is_any_open(&response.ctx) {
        egui::Tooltip::for_enabled(&response).gap(6.0).show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.add(egui::Label::new(egui::RichText::new(tip).size(12.0)));
        });
    }
    response
}

pub fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    active: bool,
    size: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), Sense::click());
    let pal = colors(ui);
    let bg = if active {
        pal.selection
    } else if response.hovered() || response.highlighted() {
        pal.hover
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), bg);
    }
    let color = if active { pal.accent } else { pal.text_muted };
    // Fixed optical size so every Lucide stroke is the same weight on the toolbar.
    let glyph = if size >= 28.0 {
        16.0
    } else {
        (size * 0.66).clamp(11.0, 16.0)
    };
    let icon_rect = Rect::from_center_size(rect.center(), egui::vec2(glyph, glyph));
    let paint_color = if response.hovered() && !active {
        pal.text
    } else {
        color
    };
    icons::paint(ui.painter(), icon_rect, icon, paint_color);
    response.on_hover_text(tip)
}

/// Grouped Back / Forward navigation pill for the top toolbar.
///
/// Moving history navigation into the toolbar keeps the table tab strip free
/// for table names directly above the grid.
pub fn toolbar_nav_cluster(ui: &mut egui::Ui) -> (bool, bool) {
    let total = egui::vec2(52.0, theme::TOOLBAR_PILL_H);
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let pal = colors(ui);
    let radius = CornerRadius::same(4);
    ui.painter().rect_filled(rect, radius, pal.button);

    let mid_x = rect.center().x.round();
    let left_rect = Rect::from_min_max(rect.min, egui::pos2(mid_x, rect.max.y));
    let right_rect = Rect::from_min_max(egui::pos2(mid_x, rect.min.y), rect.max);

    let left_hit = show_toolbar_tooltip(
        ui.interact(
            left_rect,
            ui.scope_id().with("toolbar-nav-back"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand),
        "Go back",
    );
    let right_hit = show_toolbar_tooltip(
        ui.interact(
            right_rect,
            ui.scope_id().with("toolbar-nav-forward"),
            Sense::click_and_drag(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand),
        "Go forward",
    );

    if toolbar_hot(&left_hit) {
        ui.painter().rect_filled(
            left_rect,
            CornerRadius {
                nw: 4,
                ne: 0,
                sw: 4,
                se: 0,
            },
            pal.hover,
        );
    }
    if toolbar_hot(&right_hit) {
        ui.painter().rect_filled(
            right_rect,
            CornerRadius {
                nw: 0,
                ne: 4,
                sw: 0,
                se: 4,
            },
            pal.hover,
        );
    }

    ui.painter()
        .rect_stroke(rect, radius, Stroke::new(1.0, pal.separator), StrokeKind::Inside);
    ui.painter().vline(
        mid_x,
        rect.y_range().shrink(4.0),
        Stroke::new(1.0, pal.separator),
    );

    let glyph = egui::vec2(13.0, 13.0);
    let left_color = if toolbar_hot(&left_hit) {
        pal.text
    } else {
        pal.text_muted
    };
    let right_color = if toolbar_hot(&right_hit) {
        pal.text
    } else {
        pal.text_muted
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(left_rect.center().round(), glyph),
        Icon::ChevronLeft,
        left_color,
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(right_rect.center().round(), glyph),
        Icon::ChevronRight,
        right_color,
    );

    (toolbar_clicked(&left_hit), toolbar_clicked(&right_hit))
}

/// TablePlus-style toolbar glyph: ~17 pt Lucide in a ~28 pt hit target.
pub fn toolbar_icon(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let (rect, response) = toolbar_button_interact(ui, theme::TOOLBAR_ICON);
    toolbar_hit_background(ui, rect, &response);
    let pal = colors(ui);
    let color = if active {
        pal.accent
    } else if toolbar_hot(&response) {
        pal.text
    } else {
        pal.text_faint
    };
    // Snap glyph rect to whole points so strokes stay crisp at 2×.
    let glyph = theme::TOOLBAR_GLYPH;
    let icon_rect = Rect::from_center_size(rect.center().round(), egui::vec2(glyph, glyph));
    icons::paint(ui.painter(), icon_rect, icon, color);
    show_toolbar_tooltip(response, tip)
}

/// "SQL" is its own toolbar button: semibold text centered in the same 28 pt target.
pub fn toolbar_sql(ui: &mut egui::Ui, tip: &str) -> egui::Response {
    toolbar_label(ui, "SQL", tip, false)
}

/// "ERD" opens the ER Diagram tab for the active schema.
pub fn toolbar_erd(ui: &mut egui::Ui, tip: &str, active: bool) -> egui::Response {
    toolbar_label(ui, "ERD", tip, active)
}

fn toolbar_label(ui: &mut egui::Ui, label: &str, tip: &str, active: bool) -> egui::Response {
    let (rect, response) = toolbar_button_interact(ui, theme::TOOLBAR_ICON);
    toolbar_hit_background(ui, rect, &response);
    let pal = colors(ui);
    let color = if active {
        pal.accent
    } else if toolbar_hot(&response) {
        pal.text
    } else {
        pal.text_faint
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        theme::semi(theme::TOOLBAR_SQL_FONT),
        color,
    );
    show_toolbar_tooltip(response, tip)
}

fn toolbar_hot(response: &egui::Response) -> bool {
    response.hovered() || response.highlighted() || response.is_pointer_button_down_on()
}

fn toolbar_hit_background(ui: &egui::Ui, rect: Rect, response: &egui::Response) {
    if !toolbar_hot(response) {
        return;
    }
    let pal = colors(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), pal.hover);
}

/// Panel toggles: outline glyphs only — accent when the panel is shown, muted when hidden.
pub fn panel_toggle(ui: &mut egui::Ui, icon: Icon, tip: &str, active: bool) -> egui::Response {
    let (rect, response) = toolbar_button_interact(ui, theme::TOOLBAR_ICON);
    toolbar_hit_background(ui, rect, &response);
    let pal = colors(ui);
    let color = if active {
        pal.accent
    } else if toolbar_hot(&response) {
        pal.text
    } else {
        pal.text_faint
    };
    let glyph = theme::TOOLBAR_GLYPH;
    let icon_rect = Rect::from_center_size(rect.center().round(), egui::vec2(glyph, glyph));
    icons::paint(ui.painter(), icon_rect, icon, color);
    show_toolbar_tooltip(response, tip)
}

pub fn search_field(
    ui: &mut egui::Ui,
    text: &mut String,
    hint: &str,
    grab_focus: bool,
) -> egui::Response {
    let height = ui.available_height().clamp(26.0, 32.0);
    // Never ask for more than the parent allocated — SidePanel persists any overflow.
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    let pal = colors(ui);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_MD), pal.input);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_MD),
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.min.x + 16.0, rect.center().y),
        egui::vec2(16.0, 16.0),
    );
    icons::paint(ui.painter(), icon_rect, Icon::Search, pal.text_faint);
    let edit_h = 20.0;
    let edit_rect = Rect::from_min_max(
        egui::pos2(rect.min.x + 30.0, (rect.center().y - edit_h * 0.5).round()),
        egui::pos2(rect.max.x - 8.0, (rect.center().y + edit_h * 0.5).round()),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(edit_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    child.spacing_mut().item_spacing = egui::Vec2::ZERO;
    let edit_id = child.make_persistent_id(("search-edit", hint));
    let punched = crate::edit_keys::punch(child.ctx(), edit_id, text);
    let edit = child.add(
        egui::TextEdit::singleline(text)
            .id(edit_id)
            .hint_text(hint)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .font(egui::TextStyle::Body)
            // Fill the allocated edit rect; never report available_width as a
            // desired size (that feedback loop grows side panels / windows).
            .desired_width(f32::INFINITY),
    );
    crate::edit_keys::finish(child.ctx(), edit_id, edit.has_focus(), punched);
    if grab_focus {
        edit.request_focus();
    }
    if edit.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_MD),
            Stroke::new(1.0, pal.accent),
            StrokeKind::Inside,
        );
    }
    // `has_focus` / `surrender_focus` follow the response id. The outer hover
    // rect is not the TextEdit, so union must keep the editor's id or Open
    // Anything never sees that the field is focused (Enter and arrows no-op).
    edit.union(response)
}

pub fn wide_button(ui: &mut egui::Ui, icon: Icon, label: &str) -> egui::Response {
    let pal = colors(ui);
    let width = ui.available_width();
    // TablePlus welcome actions are 76 px at 2× → 38 pt.
    let height = 38.0;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let bg = if response.hovered() {
        pal.hover
    } else {
        pal.button
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(theme::RADIUS_LG), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(theme::RADIUS_LG),
        Stroke::new(
            1.0,
            if response.hovered() {
                pal.text_faint
            } else {
                pal.separator
            },
        ),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_min_size(rect.min + egui::vec2(14.0, 11.0), egui::vec2(16.0, 16.0));
    icons::paint(ui.painter(), icon_rect, icon, pal.text);
    ui.painter().text(
        rect.left_center() + egui::vec2(44.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::semi(14.0),
        pal.text,
    );
    response
}

/// Brand mark for the welcome panel — TableX Grid X app icon.
///
/// The icon is resampled on the CPU to the exact physical pixel size it is shown
/// at (area-averaged from the 1024 px master) and drawn on the pixel grid, so it
/// stays crisp: GPU linear filtering of a much larger texture (no mipmaps) gave
/// jagged corners and bright rim slivers.
pub fn logo(ui: &mut egui::Ui, rect: Rect) {
    let ppp = ui.ctx().pixels_per_point();
    let side_px = (rect.width().min(rect.height()) * ppp).round().max(1.0) as usize;
    let texture = brand_logo_texture(ui.ctx(), side_px);
    // Snap to whole physical pixels so texels map 1:1 to screen pixels.
    let side = side_px as f32 / ppp;
    let min = egui::pos2(
        ((rect.center().x - side / 2.0) * ppp).round() / ppp,
        ((rect.center().y - side / 2.0) * ppp).round() / ppp,
    );
    ui.painter().image(
        texture.id(),
        Rect::from_min_size(min, egui::vec2(side, side)),
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn brand_logo_texture(ctx: &egui::Context, side_px: usize) -> egui::TextureHandle {
    let key = egui::Id::unique(egui::IdSalt::new("tablex-brand-logo")).with(side_px);
    if let Some(tex) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(key)) {
        return tex;
    }
    // Squircle app icon (transparent outside), 1024 px master.
    const PNG: &[u8] = include_bytes!("../../../assets/icons/appicon-1024.png");
    let image = match eframe::icon_data::from_png_bytes(PNG) {
        Ok(icon) => downscale_rgba(&icon.rgba, icon.width as usize, icon.height as usize, side_px),
        Err(_) => egui::ColorImage::new([1, 1], vec![theme::hex(0x2dd4bf)]),
    };
    let tex = ctx.load_texture("tablex-brand-logo", image, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(key, tex.clone()));
    tex
}

/// Area-average (box filter with fractional coverage) downscale of straight-alpha
/// RGBA to `side`×`side`, averaging in premultiplied space so transparent edges
/// do not bleed dark or light fringes.
fn downscale_rgba(rgba: &[u8], w: usize, h: usize, side: usize) -> egui::ColorImage {
    let side = side.max(1);
    let sx = w as f32 / side as f32;
    let sy = h as f32 / side as f32;
    let mut out = Vec::with_capacity(side * side);
    for oy in 0..side {
        let y0 = oy as f32 * sy;
        let y1 = y0 + sy;
        for ox in 0..side {
            let x0 = ox as f32 * sx;
            let x1 = x0 + sx;
            let (mut r, mut g, mut b, mut a, mut wsum) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            let mut y = y0.floor() as usize;
            while (y as f32) < y1 && y < h {
                let wy = (y1.min(y as f32 + 1.0) - y0.max(y as f32)).max(0.0);
                let mut x = x0.floor() as usize;
                while (x as f32) < x1 && x < w {
                    let wx = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).max(0.0);
                    let wgt = wx * wy;
                    let i = (y * w + x) * 4;
                    let pa = rgba[i + 3] as f32 / 255.0;
                    r += rgba[i] as f32 * pa * wgt;
                    g += rgba[i + 1] as f32 * pa * wgt;
                    b += rgba[i + 2] as f32 * pa * wgt;
                    a += pa * wgt;
                    wsum += wgt;
                    x += 1;
                }
                y += 1;
            }
            if wsum <= 0.0 || a <= 0.0 {
                out.push(Color32::TRANSPARENT);
                continue;
            }
            let alpha = a / wsum;
            out.push(Color32::from_rgba_unmultiplied(
                (r / a).round().clamp(0.0, 255.0) as u8,
                (g / a).round().clamp(0.0, 255.0) as u8,
                (b / a).round().clamp(0.0, 255.0) as u8,
                (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
            ));
        }
    }
    egui::ColorImage::new([side, side], out)
}

pub fn empty_mark(painter: &egui::Painter, center: egui::Pos2, pal: Palette) {
    let card = Rect::from_center_size(center, egui::vec2(168.0, 112.0));
    painter.rect_filled(card, CornerRadius::ZERO, pal.elevated);
    painter.rect_stroke(
        card,
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.separator),
        StrokeKind::Inside,
    );
    let stroke = Stroke::new(2.0, pal.text_faint);
    let left = card.left() + 28.0;
    let right = card.right() - 28.0;
    for (index, y) in [0.34, 0.5, 0.66].into_iter().enumerate() {
        let end = if index == 2 { right - 28.0 } else { right };
        painter.hline(
            egui::Rangef::new(left, end),
            card.top() + card.height() * y,
            stroke,
        );
    }
    painter.circle_filled(card.right_top() + egui::vec2(-22.0, 22.0), 8.0, pal.accent);
}

pub fn error_banner(ui: &mut egui::Ui, message: &str) {
    connect_error_banner(ui, "Error", message);
}

/// Inline connection error: short title + readable driver detail.
pub fn connect_error_banner(ui: &mut egui::Ui, title: &str, detail: &str) {
    let pal = colors(ui);
    let max_w = ui.available_width();
    Frame::new()
        .fill(pal.danger_bg)
        .inner_margin(Margin::symmetric(10, 8))
        .corner_radius(theme::RADIUS_MD)
        .show(ui, |ui| {
            // Wrap inside the parent width so long driver messages cannot widen dialogs.
            ui.set_max_width(max_w);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(title)
                        .color(pal.danger)
                        .strong()
                        .size(13.0),
                )
                .wrap(),
            );
            if detail != title && !detail.is_empty() {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(detail).color(pal.danger).size(12.0))
                        .wrap(),
                );
            }
        });
}

pub fn success_banner(ui: &mut egui::Ui, title: &str, detail: &str) {
    let pal = colors(ui);
    let max_w = ui.available_width();
    Frame::new()
        .fill(pal.ok_bg)
        .inner_margin(Margin::symmetric(10, 8))
        .corner_radius(theme::RADIUS_MD)
        .show(ui, |ui| {
            ui.set_max_width(max_w);
            ui.add(
                egui::Label::new(egui::RichText::new(title).color(pal.ok).strong().size(13.0))
                    .wrap(),
            );
            if !detail.is_empty() {
                ui.add_space(2.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(detail).color(pal.ok).size(12.0)).wrap(),
                );
            }
        });
}

pub fn section_header(
    ui: &mut egui::Ui,
    id: egui::Id,
    title: &str,
    icon: Icon,
    open: bool,
) -> bool {
    let pal = colors(ui);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.hover);
    }
    let chevron = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.left() + 8.0, rect.center().y),
            egui::vec2(10.0, 10.0),
        ),
        chevron,
        pal.text_faint,
    );
    let mut painter = ui.painter().clone();
    painter.shrink_clip_rect(rect.shrink2(egui::vec2(18.0, 0.0)));
    painter.text(
        rect.left_center() + egui::vec2(18.0, 0.0),
        Align2::LEFT_CENTER,
        title,
        theme::semi(11.5),
        pal.text_muted,
    );
    let _ = id;
    let _ = icon;
    if response.clicked() {
        !open
    } else {
        open
    }
}

/// One combo / dropdown row. The whole row is the click target, including the
/// glyph itself. `selectable_value` misses clicks on short labels like `>`.
pub fn combo_select<T: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    value: T,
    label: impl AsRef<str>,
) -> egui::Response {
    let label = label.as_ref();
    let selected = *current == value;
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), theme::ui(13.0), Color32::WHITE)
        .size()
        .x;
    let width = ui.available_width().max(text_w + 16.0);
    let height = ui.spacing().interact_size.y.max(22.0);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
    let pal = colors(ui);
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.accent);
    } else if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, pal.selection);
    }
    ui.painter().text(
        rect.left_center() + egui::vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        label,
        theme::ui(13.0),
        if response.hovered() {
            Color32::WHITE
        } else {
            pal.text
        },
    );
    if response.clicked() && !selected {
        *current = value;
    }
    response
}

pub fn faint(text: impl Into<String>, pal: Palette) -> egui::RichText {
    egui::RichText::new(text.into())
        .color(pal.text_faint)
        .size(12.0)
}

#[cfg(test)]
mod tests {
    use super::combo_select;
    use eframe::egui::{self, Context, Event, PointerButton, Pos2, Rect, Vec2};

    fn screen() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            focused: true,
            ..Default::default()
        }
    }

    #[test]
    fn clicking_the_operator_glyph_selects_the_row() {
        let ctx = Context::default();
        let mut picked = "eq".to_string();
        let mut glyph = Pos2::ZERO;
        {
            let mut discover = |ui: &mut egui::Ui| {
                let response = combo_select(ui, &mut picked, "gt".to_string(), ">");
                glyph = response.rect.left_center() + Vec2::new(10.0, 0.0);
                assert!(response.rect.contains(glyph));
                assert!(response.rect.width() > 80.0, "{}", response.rect.width());
            };
            let mut full = ctx.run_ui(screen(), &mut discover);
            full.textures_delta.clear();
        }
        let mut paint = |ui: &mut egui::Ui| {
            combo_select(ui, &mut picked, "gt".to_string(), ">");
        };
        let mut input = screen();
        input.events.push(Event::PointerMoved(glyph));
        input.events.push(Event::PointerButton {
            pos: glyph,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(input.clone(), &mut paint);
        full.textures_delta.clear();
        input.events.pop();
        input.events.push(Event::PointerButton {
            pos: glyph,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        let mut full = ctx.run_ui(input, &mut paint);
        full.textures_delta.clear();
        assert_eq!(picked, "gt");
    }

    #[test]
    fn toolbar_hover_shows_description_tooltip() {
        let ctx = Context::default();
        let mut center = Pos2::ZERO;
        let mut first = screen();
        first.time = Some(0.0);
        let full = ctx.run_ui(first, |ui| {
            let r = super::toolbar_icon(
                ui,
                crate::icons::Icon::Database,
                "See all databases & schemas",
                false,
            );
            center = r.rect.center();
        });
        full.drop_without_applying_deltas();

        let mut move_in = screen();
        move_in.time = Some(1.0);
        move_in.events.push(Event::PointerMoved(center));
        let full = ctx.run_ui(move_in, |ui| {
            let _ = super::toolbar_icon(
                ui,
                crate::icons::Icon::Database,
                "See all databases & schemas",
                false,
            );
        });
        full.drop_without_applying_deltas();

        let mut settled = screen();
        settled.time = Some(2.0);
        let mut tooltip_open = false;
        let full = ctx.run_ui(settled, |ui| {
            let r = super::toolbar_icon(
                ui,
                crate::icons::Icon::Database,
                "See all databases & schemas",
                false,
            );
            tooltip_open = r.is_tooltip_open();
        });
        full.drop_without_applying_deltas();

        assert!(tooltip_open, "toolbar icon should show its hover tooltip");
    }

    #[test]
    fn panel_toggle_click_is_not_stolen_by_toolbar_drag_chrome() {
        let ctx = Context::default();
        let mut center = Pos2::ZERO;
        let mut toggled = false;
        let mut chrome_dragged = false;

        let mut run_frame = |events: Vec<Event>| {
            let mut input = screen();
            input.events = events;
            let full = ctx.run_ui(input, |ui| {
                let bar = ui.max_rect();
                let chrome = ui.interact(
                    bar,
                    ui.scope_id().with("toolbar-chrome"),
                    egui::Sense::click_and_drag(),
                );
                let btn = super::panel_toggle(
                    ui,
                    crate::icons::Icon::SidebarRight,
                    "Toggle right inspector",
                    false,
                );
                center = btn.rect.center();
                if super::toolbar_clicked(&btn) {
                    toggled = true;
                }
                if chrome.drag_started_by(PointerButton::Primary)
                    || chrome.dragged_by(PointerButton::Primary)
                {
                    chrome_dragged = true;
                }
            });
            full.drop_without_applying_deltas();
        };

        run_frame(vec![]);
        let drifted = center + Vec2::new(8.0, 2.0);
        run_frame(vec![Event::PointerMoved(center)]);
        run_frame(vec![Event::PointerButton {
            pos: center,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        }]);
        run_frame(vec![Event::PointerMoved(drifted)]);
        run_frame(vec![Event::PointerButton {
            pos: drifted,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        }]);

        assert!(toggled, "panel toggle should activate even with slight trackpad drift");
        assert!(!chrome_dragged, "toolbar chrome must not steal drag from a panel toggle");
    }
}
