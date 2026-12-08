use octara_core::model::scene::geometry::{Rect, Size};
use octara_core::model::scene::paint::{Path, PathStyle, Transform, VectorIcon};

pub(crate) fn fit(view: Rect, rect: Rect) -> Rect {
    if view.is_empty() || rect.is_empty() {
        return Rect::default();
    }
    let scale = (rect.w / view.w).min(rect.h / view.h);
    let size = Size::new(view.w * scale, view.h * scale);
    Rect::new(rect.x + (rect.w - size.width) * 0.5, rect.y + (rect.h - size.height) * 0.5, size.width, size.height)
}

pub(crate) fn each_shape(icon: &VectorIcon, rect: Rect, mut emit: impl FnMut(&Path, &PathStyle, Transform)) {
    let view = icon.view_box;
    let placed = fit(view, rect);
    if placed.is_empty() {
        return;
    }
    let scale = placed.w / view.w;
    let transform =
        Transform::translate(-view.x, -view.y).then(&Transform::scale(scale, scale)).then(&Transform::translate(placed.x, placed.y));
    for shape in icon.shapes.iter() {
        emit(&shape.path, &shape.style, transform);
    }
}
