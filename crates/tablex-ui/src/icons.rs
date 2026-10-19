//! Small monochrome icons painted by egui. They are original geometry, not a
//! third-party icon font, so the toolbar does not depend on emoji or text labels.

use eframe::egui::{self, Color32, Pos2, Rect, Shape, Stroke, StrokeKind};

#[derive(Clone, Copy)]
pub enum Icon {
    Plus,
    Search,
    ChevronDown,
    ChevronRight,
    ChevronLeft,
    Table,
    View,
    Function,
    SidebarLeft,
    SidebarRight,
    Trash,
    Play,
    Refresh,
    Backup,
    Restore,
    Plug,
    Sun,
    Moon,
    Close,
    Home,
    History,
    Query,
    Import,
    Sliders,
    CircleX,
    Eye,
    ListArrow,
    Lock,
    Unlock,
    Database,
}

pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let stroke = Stroke::new((rect.width() * 0.09).clamp(1.15, 1.7), color);
    match icon {
        Icon::Plus => {
            line(painter, rect, 0.22, 0.5, 0.78, 0.5, stroke);
            line(painter, rect, 0.5, 0.22, 0.5, 0.78, stroke);
        }
        Icon::Search => {
            painter.circle_stroke(at(rect, 0.42, 0.42), rect.width() * 0.22, stroke);
            line(painter, rect, 0.58, 0.58, 0.8, 0.8, stroke);
        }
        Icon::ChevronDown => {
            line(painter, rect, 0.22, 0.38, 0.5, 0.66, stroke);
            line(painter, rect, 0.5, 0.66, 0.78, 0.38, stroke);
        }
        Icon::ChevronRight => {
            line(painter, rect, 0.36, 0.22, 0.64, 0.5, stroke);
            line(painter, rect, 0.64, 0.5, 0.36, 0.78, stroke);
        }
        Icon::ChevronLeft => {
            line(painter, rect, 0.64, 0.22, 0.36, 0.5, stroke);
            line(painter, rect, 0.36, 0.5, 0.64, 0.78, stroke);
        }
        Icon::Table => {
            let inner = rect.shrink(rect.width() * 0.16);
            painter.rect_stroke(inner, 1.5, stroke, StrokeKind::Inside);
            painter.hline(inner.x_range(), inner.top() + inner.height() * 0.34, stroke);
            painter.hline(inner.x_range(), inner.top() + inner.height() * 0.67, stroke);
        }
        Icon::View => {
            painter.circle_stroke(at(rect, 0.5, 0.5), rect.width() * 0.22, stroke);
            painter.circle_filled(at(rect, 0.5, 0.5), rect.width() * 0.08, color);
            line(painter, rect, 0.18, 0.5, 0.28, 0.5, stroke);
            line(painter, rect, 0.72, 0.5, 0.82, 0.5, stroke);
        }
        Icon::Function => {
            line(painter, rect, 0.38, 0.18, 0.28, 0.18, stroke);
            line(painter, rect, 0.28, 0.18, 0.28, 0.82, stroke);
            line(painter, rect, 0.28, 0.82, 0.38, 0.82, stroke);
            line(painter, rect, 0.62, 0.18, 0.72, 0.18, stroke);
            line(painter, rect, 0.72, 0.18, 0.72, 0.82, stroke);
            line(painter, rect, 0.72, 0.82, 0.62, 0.82, stroke);
            line(painter, rect, 0.36, 0.5, 0.64, 0.5, stroke);
        }
        Icon::SidebarLeft => panel(painter, rect, stroke, Side::Left),
        Icon::SidebarRight => panel(painter, rect, stroke, Side::Right),
        Icon::Trash => {
            line(painter, rect, 0.22, 0.28, 0.78, 0.28, stroke);
            line(painter, rect, 0.4, 0.16, 0.6, 0.16, stroke);
            line(painter, rect, 0.4, 0.16, 0.4, 0.28, stroke);
            line(painter, rect, 0.6, 0.16, 0.6, 0.28, stroke);
            line(painter, rect, 0.28, 0.28, 0.34, 0.82, stroke);
            line(painter, rect, 0.72, 0.28, 0.66, 0.82, stroke);
            line(painter, rect, 0.34, 0.82, 0.66, 0.82, stroke);
            line(painter, rect, 0.44, 0.4, 0.46, 0.7, stroke);
            line(painter, rect, 0.56, 0.4, 0.54, 0.7, stroke);
        }
        Icon::Play => {
            painter.add(Shape::convex_polygon(
                vec![at(rect, 0.3, 0.2), at(rect, 0.3, 0.8), at(rect, 0.8, 0.5)],
                color,
                Stroke::NONE,
            ));
        }
        Icon::Refresh => {
            line(painter, rect, 0.72, 0.28, 0.5, 0.22, stroke);
            line(painter, rect, 0.5, 0.22, 0.42, 0.4, stroke);
            line(painter, rect, 0.5, 0.22, 0.72, 0.42, stroke);
            line(painter, rect, 0.72, 0.42, 0.78, 0.62, stroke);
            line(painter, rect, 0.78, 0.62, 0.58, 0.78, stroke);
            line(painter, rect, 0.58, 0.78, 0.32, 0.7, stroke);
            line(painter, rect, 0.32, 0.7, 0.24, 0.48, stroke);
            line(painter, rect, 0.24, 0.48, 0.36, 0.3, stroke);
        }
        Icon::Backup => {
            line(painter, rect, 0.2, 0.62, 0.8, 0.62, stroke);
            line(painter, rect, 0.2, 0.62, 0.2, 0.82, stroke);
            line(painter, rect, 0.8, 0.62, 0.8, 0.82, stroke);
            line(painter, rect, 0.2, 0.82, 0.8, 0.82, stroke);
            line(painter, rect, 0.5, 0.16, 0.5, 0.5, stroke);
            line(painter, rect, 0.34, 0.36, 0.5, 0.52, stroke);
            line(painter, rect, 0.66, 0.36, 0.5, 0.52, stroke);
        }
        Icon::Restore => {
            line(painter, rect, 0.2, 0.62, 0.8, 0.62, stroke);
            line(painter, rect, 0.2, 0.62, 0.2, 0.82, stroke);
            line(painter, rect, 0.8, 0.62, 0.8, 0.82, stroke);
            line(painter, rect, 0.2, 0.82, 0.8, 0.82, stroke);
            line(painter, rect, 0.5, 0.5, 0.5, 0.16, stroke);
            line(painter, rect, 0.34, 0.32, 0.5, 0.16, stroke);
            line(painter, rect, 0.66, 0.32, 0.5, 0.16, stroke);
        }
        Icon::Plug => {
            line(painter, rect, 0.36, 0.14, 0.36, 0.34, stroke);
            line(painter, rect, 0.64, 0.14, 0.64, 0.34, stroke);
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.26, 0.34), at(rect, 0.74, 0.62)),
                2.0,
                stroke,
                StrokeKind::Inside,
            );
            line(painter, rect, 0.5, 0.62, 0.5, 0.86, stroke);
        }
        Icon::Sun => {
            painter.circle_stroke(rect.center(), rect.width() * 0.16, stroke);
            for (x0, y0, x1, y1) in [
                (0.5, 0.08, 0.5, 0.22),
                (0.5, 0.78, 0.5, 0.92),
                (0.08, 0.5, 0.22, 0.5),
                (0.78, 0.5, 0.92, 0.5),
                (0.2, 0.2, 0.3, 0.3),
                (0.7, 0.7, 0.8, 0.8),
                (0.8, 0.2, 0.7, 0.3),
                (0.3, 0.7, 0.2, 0.8),
            ] {
                line(painter, rect, x0, y0, x1, y1, stroke);
            }
        }
        Icon::Moon => {
            line(painter, rect, 0.62, 0.18, 0.42, 0.22, stroke);
            line(painter, rect, 0.42, 0.22, 0.28, 0.42, stroke);
            line(painter, rect, 0.28, 0.42, 0.32, 0.66, stroke);
            line(painter, rect, 0.32, 0.66, 0.5, 0.82, stroke);
            line(painter, rect, 0.5, 0.82, 0.7, 0.7, stroke);
            line(painter, rect, 0.7, 0.7, 0.66, 0.46, stroke);
            line(painter, rect, 0.66, 0.46, 0.48, 0.4, stroke);
            line(painter, rect, 0.48, 0.4, 0.58, 0.48, stroke);
            line(painter, rect, 0.58, 0.48, 0.5, 0.64, stroke);
        }
        Icon::Close => {
            line(painter, rect, 0.28, 0.28, 0.72, 0.72, stroke);
            line(painter, rect, 0.72, 0.28, 0.28, 0.72, stroke);
        }
        Icon::Home => {
            line(painter, rect, 0.16, 0.46, 0.5, 0.16, stroke);
            line(painter, rect, 0.5, 0.16, 0.84, 0.46, stroke);
            line(painter, rect, 0.28, 0.44, 0.28, 0.82, stroke);
            line(painter, rect, 0.72, 0.44, 0.72, 0.82, stroke);
            line(painter, rect, 0.28, 0.82, 0.72, 0.82, stroke);
        }
        Icon::History => {
            painter.circle_stroke(at(rect, 0.48, 0.52), rect.width() * 0.26, stroke);
            line(painter, rect, 0.48, 0.52, 0.48, 0.32, stroke);
            line(painter, rect, 0.48, 0.52, 0.64, 0.58, stroke);
            line(painter, rect, 0.7, 0.18, 0.84, 0.18, stroke);
            line(painter, rect, 0.84, 0.18, 0.84, 0.32, stroke);
        }
        Icon::Query => {
            let inner = Rect::from_min_max(at(rect, 0.24, 0.12), at(rect, 0.76, 0.88));
            painter.rect_stroke(inner, 1.5, stroke, StrokeKind::Inside);
            line(painter, rect, 0.36, 0.38, 0.64, 0.38, stroke);
            line(painter, rect, 0.36, 0.52, 0.64, 0.52, stroke);
            line(painter, rect, 0.36, 0.66, 0.54, 0.66, stroke);
        }
        Icon::Import => {
            line(painter, rect, 0.22, 0.58, 0.22, 0.82, stroke);
            line(painter, rect, 0.22, 0.82, 0.78, 0.82, stroke);
            line(painter, rect, 0.78, 0.82, 0.78, 0.58, stroke);
            line(painter, rect, 0.5, 0.14, 0.5, 0.62, stroke);
            line(painter, rect, 0.34, 0.46, 0.5, 0.64, stroke);
            line(painter, rect, 0.66, 0.46, 0.5, 0.64, stroke);
        }
        Icon::Sliders => {
            line(painter, rect, 0.16, 0.28, 0.84, 0.28, stroke);
            line(painter, rect, 0.16, 0.50, 0.84, 0.50, stroke);
            line(painter, rect, 0.16, 0.72, 0.84, 0.72, stroke);
            painter.circle_filled(at(rect, 0.64, 0.28), rect.width() * 0.09, color);
            painter.circle_filled(at(rect, 0.36, 0.50), rect.width() * 0.09, color);
            painter.circle_filled(at(rect, 0.72, 0.72), rect.width() * 0.09, color);
        }
        Icon::CircleX => {
            painter.circle_stroke(at(rect, 0.5, 0.5), rect.width() * 0.34, stroke);
            line(painter, rect, 0.38, 0.38, 0.62, 0.62, stroke);
            line(painter, rect, 0.62, 0.38, 0.38, 0.62, stroke);
        }
        Icon::Eye => {
            curve(
                painter,
                rect,
                (0.08, 0.50),
                (0.50, 0.14),
                (0.92, 0.50),
                stroke,
            );
            curve(
                painter,
                rect,
                (0.08, 0.50),
                (0.50, 0.86),
                (0.92, 0.50),
                stroke,
            );
            painter.circle_stroke(at(rect, 0.5, 0.5), rect.width() * 0.14, stroke);
            painter.circle_filled(at(rect, 0.5, 0.5), rect.width() * 0.07, color);
        }
        Icon::ListArrow => {
            line(painter, rect, 0.12, 0.28, 0.48, 0.28, stroke);
            line(painter, rect, 0.12, 0.50, 0.42, 0.50, stroke);
            line(painter, rect, 0.12, 0.72, 0.48, 0.72, stroke);
            line(painter, rect, 0.56, 0.50, 0.88, 0.50, stroke);
            line(painter, rect, 0.72, 0.34, 0.90, 0.50, stroke);
            line(painter, rect, 0.90, 0.50, 0.72, 0.66, stroke);
        }
        Icon::Lock => {
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.26, 0.46), at(rect, 0.74, 0.84)),
                1.5,
                stroke,
                StrokeKind::Inside,
            );
            line(painter, rect, 0.36, 0.48, 0.36, 0.34, stroke);
            line(painter, rect, 0.36, 0.34, 0.64, 0.34, stroke);
            line(painter, rect, 0.64, 0.34, 0.64, 0.48, stroke);
            painter.circle_filled(at(rect, 0.5, 0.62), rect.width() * 0.06, color);
        }
        Icon::Unlock => {
            painter.rect_stroke(
                Rect::from_min_max(at(rect, 0.26, 0.46), at(rect, 0.74, 0.84)),
                1.5,
                stroke,
                StrokeKind::Inside,
            );
            line(painter, rect, 0.36, 0.48, 0.36, 0.30, stroke);
            line(painter, rect, 0.36, 0.30, 0.72, 0.30, stroke);
            line(painter, rect, 0.72, 0.30, 0.72, 0.42, stroke);
        }
        Icon::Database => {
            let rx = rect.width() * 0.30;
            let ry = rect.height() * 0.11;
            painter.add(egui::epaint::EllipseShape::stroke(
                at(rect, 0.50, 0.26),
                egui::vec2(rx, ry),
                stroke,
            ));
            line(painter, rect, 0.20, 0.26, 0.20, 0.74, stroke);
            line(painter, rect, 0.80, 0.26, 0.80, 0.74, stroke);
            curve(
                painter,
                rect,
                (0.20, 0.50),
                (0.50, 0.70),
                (0.80, 0.50),
                stroke,
            );
            curve(
                painter,
                rect,
                (0.20, 0.74),
                (0.50, 0.94),
                (0.80, 0.74),
                stroke,
            );
        }
    }
}

enum Side {
    Left,
    Right,
}

fn panel(painter: &egui::Painter, rect: Rect, stroke: Stroke, side: Side) {
    let inner = rect.shrink(rect.width() * 0.16);
    painter.rect_stroke(inner, 1.5, stroke, StrokeKind::Inside);
    match side {
        Side::Left => {
            painter.vline(inner.left() + inner.width() * 0.32, inner.y_range(), stroke);
        }
        Side::Right => {
            painter.vline(inner.left() + inner.width() * 0.68, inner.y_range(), stroke);
        }
    }
}

fn at(rect: Rect, x: f32, y: f32) -> Pos2 {
    rect.min + egui::vec2(rect.width() * x, rect.height() * y)
}

fn line(painter: &egui::Painter, rect: Rect, x0: f32, y0: f32, x1: f32, y1: f32, stroke: Stroke) {
    painter.line_segment([at(rect, x0, y0), at(rect, x1, y1)], stroke);
}

fn curve(
    painter: &egui::Painter,
    rect: Rect,
    start: (f32, f32),
    control: (f32, f32),
    end: (f32, f32),
    stroke: Stroke,
) {
    painter.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
        [
            at(rect, start.0, start.1),
            at(rect, control.0, control.1),
            at(rect, end.0, end.1),
        ],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
}
