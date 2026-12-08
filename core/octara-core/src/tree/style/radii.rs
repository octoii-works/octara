//! Derive a nested corner from the closest rounded container's content inset.

use crate::model::{
    scene::geometry::{Edges, LayoutBox},
    scene::style::{CornerRadius, LayoutLength},
    theme::{ControlShape, RadiusToken, Theme},
};
use crate::tree::{NodeId, Tree};

// A negative infinity delegates concentric radius resolution to the laid-out ancestor chain.
const LAYOUT_RADIUS: f32 = f32::NEG_INFINITY;
const LAYOUT_CONTROL_RADIUS: f32 = -1.0;

fn follows_layout(radii: [f32; 4]) -> bool {
    radii.contains(&LAYOUT_RADIUS) || radii.contains(&LAYOUT_CONTROL_RADIUS)
}

pub(super) fn radius(radius: CornerRadius, theme: &Theme, parent: Option<f32>) -> f32 {
    match radius {
        CornerRadius::Px(pixels) => pixels.max(0.0),
        CornerRadius::Token(token) => theme.radius_of(token).max(0.0),
        CornerRadius::Full => f32::INFINITY,
        CornerRadius::Concentric => match parent {
            Some(LAYOUT_RADIUS) => LAYOUT_RADIUS,
            Some(radius) => radius.max(0.0),
            None => theme.concentric_radius(),
        },
        CornerRadius::Control => match theme.metrics.control_shape {
            ControlShape::Pill => f32::INFINITY,
            ControlShape::Sharp => theme.radius_of(RadiusToken::ExtraSmall).max(0.0),
            ControlShape::Rounded => match parent {
                Some(LAYOUT_RADIUS) => LAYOUT_CONTROL_RADIUS,
                Some(radius) => radius.max(theme.min_control_radius()),
                None => theme.concentric_radius(),
            },
        },
    }
}

pub(super) fn child_radius(radius: [f32; 4], inherited: Option<f32>, padding: Edges<LayoutLength>) -> Option<f32> {
    if radius.contains(&f32::INFINITY) || follows_layout(radius) {
        return Some(LAYOUT_RADIUS);
    }
    let outer = fixed_radius(radius).or(inherited)?;
    let padding = [padding.top, padding.right, padding.bottom, padding.left];
    if outer == LAYOUT_RADIUS || padding.iter().any(|edge| !matches!(edge, LayoutLength::Px(_))) {
        return Some(LAYOUT_RADIUS);
    }
    let inset = padding.map(|edge| edge.resolve(0.0)).into_iter().fold(0.0, f32::max);
    Some((outer - inset).max(0.0))
}

fn fixed_radius(radius: [f32; 4]) -> Option<f32> {
    radius.into_iter().filter(|&value| value.is_finite() && value > 0.0).reduce(f32::max)
}

impl Tree {
    /// Resolves concentric corners whose ancestor uses a capsule or size-dependent padding.
    pub fn layout_corner_radii(&self, node: NodeId, mut layout: impl FnMut(NodeId) -> Option<LayoutBox>) -> [f32; 4] {
        let mut corners = self.visual(node).radius;
        if !follows_layout(corners) {
            return corners;
        }
        let mut inset = 0.0_f32;
        let mut control_floor = 0.0_f32;
        let mut ancestors = std::iter::successors(self.logical_parent(node), |&parent| self.logical_parent(parent));
        let outer = ancestors.find_map(|ancestor| {
            let bounds = layout(ancestor)?;
            control_floor = control_floor.max(self.theme_at(ancestor).min_control_radius() - inset);
            let padding = bounds.padding;
            inset += [padding.top, padding.right, padding.bottom, padding.left].into_iter().fold(0.0, f32::max);
            let radius = self.visual(ancestor).radius;
            if radius.contains(&f32::INFINITY) {
                let outer = bounds.rect.corner_radii(radius).into_iter().fold(0.0, f32::max);
                return Some(outer - inset);
            }
            let fixed = fixed_radius(radius);
            if follows_layout(radius) {
                control_floor = control_floor.max(fixed.unwrap_or_default() - inset);
                return None;
            }
            fixed.map(|radius| radius - inset)
        });
        let theme = self.theme_at(node);
        let radius = outer.unwrap_or_else(|| theme.concentric_radius()).max(0.0);
        for corner in &mut corners {
            if *corner == LAYOUT_RADIUS {
                *corner = radius;
            } else if *corner == LAYOUT_CONTROL_RADIUS {
                *corner = radius.max(control_floor).max(theme.min_control_radius());
            }
        }
        corners
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::theme::ColorScheme;

    #[test]
    fn control_corners_use_the_theme_minimum_and_concentric_corners_use_the_actual_inset() {
        let theme = Theme::default().override_with(|theme| theme.metrics.min_control_radius = 7.0);
        assert_eq!(radius(CornerRadius::Concentric, &theme, None), 8.0);
        assert_eq!(radius(CornerRadius::Concentric, &theme, Some(15.0)), 15.0);
        assert_eq!(radius(CornerRadius::Concentric, &theme, Some(3.0)), 3.0);
        assert_eq!(radius(CornerRadius::Control, &theme, Some(3.0)), 7.0);

        let pill = theme.clone().with_control_shape(ControlShape::Pill);
        assert_eq!(radius(CornerRadius::Control, &pill, Some(7.0)), f32::INFINITY);
        assert_eq!(radius(CornerRadius::Px(12.0), &pill, Some(7.0)), 12.0);

        let sharp = theme.with_control_shape(ControlShape::Sharp);
        assert_eq!(radius(CornerRadius::Control, &sharp, Some(LAYOUT_RADIUS)), 4.0);
        assert_eq!(radius(CornerRadius::Full, &sharp, Some(7.0)), f32::INFINITY);
    }

    #[test]
    fn nested_padding_reduces_corner_radius_and_clamps_at_zero() {
        let padding = [LayoutLength::Px(5.0); 4].into();
        let terminal = Theme::terminal(ColorScheme::Dark);
        assert_eq!(child_radius([14.0; 4], None, padding), Some(9.0));
        assert_eq!(child_radius([0.0; 4], Some(9.0), padding), Some(4.0));
        assert_eq!(child_radius([1.0; 4], None, padding), Some(0.0));
        assert_eq!(radius(CornerRadius::Concentric, &terminal, None), 1.0);
        assert_eq!(Theme::terminal_logical_pixels(ColorScheme::Dark).min_control_radius(), 6.0);
    }
}
