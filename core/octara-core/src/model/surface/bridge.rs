//! Values shared by Rust and platform bridges through `OctaraBridge.h`.
//!
//! Coordinates use logical pixels. Pointer-bearing values are borrowed and carry
//! no allocation or ownership across the boundary.

use crate::model::scene::geometry::{Edges, Point, Rect, Size};
use crate::model::theme::Color;
use color::{AlphaColor, LinearSrgb};
use std::{ffi::c_void, marker::PhantomData, ptr::NonNull};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FfiPoint {
    pub x: f32,
    pub y: f32,
}

impl From<Point> for FfiPoint {
    fn from(point: Point) -> Self {
        Self { x: point.x, y: point.y }
    }
}

impl From<FfiPoint> for Point {
    fn from(point: FfiPoint) -> Self {
        Self::new(point.x, point.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FfiSize {
    pub width: f32,
    pub height: f32,
}

impl From<Size> for FfiSize {
    fn from(size: Size) -> Self {
        Self { width: size.width, height: size.height }
    }
}

impl From<FfiSize> for Size {
    fn from(size: FfiSize) -> Self {
        Self::new(size.width, size.height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FfiRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl From<Rect> for FfiRect {
    fn from(rect: Rect) -> Self {
        Self { x: rect.x, y: rect.y, width: rect.w, height: rect.h }
    }
}

impl From<FfiRect> for Rect {
    fn from(rect: FfiRect) -> Self {
        Self::new(rect.x, rect.y, rect.width, rect.height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FfiInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl From<Edges> for FfiInsets {
    fn from(edges: Edges) -> Self {
        Self { top: edges.top, right: edges.right, bottom: edges.bottom, left: edges.left }
    }
}

impl From<FfiInsets> for Edges {
    fn from(insets: FfiInsets) -> Self {
        Self::from([insets.top, insets.right, insets.bottom, insets.left])
    }
}

/// Straight-alpha RGBA. The bridge signature specifies whether the RGB channels are
/// sRGB (the `Color` conversions) or linear sRGB (the explicit linear conversions).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct FfiColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl FfiColor {
    pub fn from_linear(color: AlphaColor<LinearSrgb>) -> Self {
        let [r, g, b, a] = color.components;
        Self { r, g, b, a }
    }

    pub fn into_linear(self) -> AlphaColor<LinearSrgb> {
        AlphaColor::new([self.r, self.g, self.b, self.a])
    }
}

impl From<Color> for FfiColor {
    fn from(color: Color) -> Self {
        let [r, g, b, a] = color.components;
        Self { r, g, b, a }
    }
}

impl From<FfiColor> for Color {
    fn from(color: FfiColor) -> Self {
        Self::new([color.r, color.g, color.b, color.a])
    }
}

/// Borrowed UTF-8. The pointed-to bytes need not be NUL-terminated and may contain NULs.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct FfiStr<'a> {
    ptr: *const u8,
    len: usize,
    lifetime: PhantomData<&'a str>,
}

impl<'a> From<&'a str> for FfiStr<'a> {
    fn from(text: &'a str) -> Self {
        Self { ptr: text.as_ptr(), len: text.len(), lifetime: PhantomData }
    }
}

impl<'a> FfiStr<'a> {
    /// Borrow a string received from Rust or a bridge without allocating.
    ///
    /// # Safety
    ///
    /// For a foreign caller, `ptr` must be non-null and the `len` bytes must form a
    /// valid, immutable UTF-8 slice that remains readable throughout `'a`.
    pub unsafe fn as_str(self) -> &'a str {
        // SAFETY: Foreign callers uphold the slice and UTF-8 invariants.
        let bytes = unsafe { std::slice::from_raw_parts(self.ptr, self.len) };
        unsafe { std::str::from_utf8_unchecked(bytes) }
    }

    pub fn as_ptr(self) -> *const u8 {
        self.ptr
    }

    pub fn len(self) -> usize {
        self.len
    }

    pub fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Borrowed, non-null opaque pointer. The caller keeps the object alive for the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
pub struct FfiHandle {
    ptr: NonNull<c_void>,
}

impl From<NonNull<c_void>> for FfiHandle {
    fn from(ptr: NonNull<c_void>) -> Self {
        Self { ptr }
    }
}

impl From<FfiHandle> for NonNull<c_void> {
    fn from(handle: FfiHandle) -> Self {
        handle.ptr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn c_layout_matches_the_header() {
        macro_rules! check {
            ($ty:ty, $size:expr, $align:expr, $($field:ident: $offset:expr),+ $(,)?) => {
                assert_eq!(size_of::<$ty>(), $size);
                assert_eq!(align_of::<$ty>(), $align);
                $(assert_eq!(offset_of!($ty, $field), $offset);)+
            };
        }
        check!(FfiPoint, 8, 4, x: 0, y: 4);
        check!(FfiSize, 8, 4, width: 0, height: 4);
        check!(FfiRect, 16, 4, x: 0, y: 4, width: 8, height: 12);
        check!(FfiInsets, 16, 4, top: 0, right: 4, bottom: 8, left: 12);
        check!(FfiColor, 16, 4, r: 0, g: 4, b: 8, a: 12);
        let pointer = size_of::<*const u8>();
        let align = align_of::<*const u8>();
        check!(FfiStr<'_>, 2 * pointer, align, ptr: 0, len: pointer);
        check!(FfiHandle, pointer, align, ptr: 0);
    }

    #[test]
    fn values_round_trip_without_normalization() {
        let point = Point::new(-1.5, 2.0);
        let size = Size::new(4.0, 8.0);
        let rect = Rect::new(-2.0, 3.0, 8.0, 4.0);
        let insets = Edges::from([1.0, 2.0, 3.0, 4.0]);
        let color = Color::new([1.25, -0.25, 0.5, 0.75]);
        let linear = AlphaColor::<LinearSrgb>::new([2.0, -0.125, 0.5, 1.0]);
        assert_eq!(Point::from(FfiPoint::from(point)), point);
        assert_eq!(Size::from(FfiSize::from(size)), size);
        assert_eq!(Rect::from(FfiRect::from(rect)), rect);
        assert_eq!(Edges::from(FfiInsets::from(insets)), insets);
        assert_eq!(Color::from(FfiColor::from(color)), color);
        assert_eq!(FfiColor::from_linear(linear).into_linear(), linear);
    }

    #[test]
    fn string_and_handle_borrow_the_input() {
        let text = String::from("翻訳\0✓");
        for text in [text.as_str(), ""] {
            let wire = FfiStr::from(text);
            assert_eq!(wire.as_ptr(), text.as_ptr());
            assert_eq!(wire.len(), text.len());
            assert_eq!(wire.is_empty(), text.is_empty());
            // SAFETY: The wire value borrows a live Rust string.
            assert_eq!(unsafe { wire.as_str() }, text);
        }
        let object = 42_u8;
        let ptr = NonNull::from(&object).cast::<c_void>();
        assert_eq!(NonNull::from(FfiHandle::from(ptr)), ptr);
    }
}
