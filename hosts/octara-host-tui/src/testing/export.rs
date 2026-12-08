mod glyph;

use super::{ScreenSnapshot, snapshot::rgb_spec};
use crate::cell;
use std::{fmt::Write as _, time::Duration};

/// An asciicast v2 stream with caller-provided timestamps.
pub struct AsciinemaRecorder {
    body: String,
    last: Duration,
}

impl AsciinemaRecorder {
    pub fn new(columns: u16, rows: u16) -> Self {
        Self { body: format!("{{\"version\":2,\"width\":{columns},\"height\":{rows}}}\n"), last: Duration::ZERO }
    }

    pub fn output(&mut self, at: Duration, bytes: &str) {
        self.event(at, 'o', bytes);
    }

    pub fn resize(&mut self, at: Duration, columns: u16, rows: u16) {
        self.event(at, 'r', &format!("{columns}x{rows}"));
    }

    fn event(&mut self, at: Duration, kind: char, value: &str) {
        self.last = self.last.max(at);
        let _ = write!(self.body, "[{:.6},\"{kind}\",\"", self.last.as_secs_f64());
        for ch in value.chars() {
            match ch {
                '"' => self.body.push_str("\\\""),
                '\\' => self.body.push_str("\\\\"),
                c if c <= '\u{1f}' => {
                    let _ = write!(self.body, "\\u{:04x}", u32::from(c));
                }
                c => self.body.push(c),
            }
        }
        self.body.push_str("\"]\n");
    }

    pub fn as_str(&self) -> &str {
        &self.body
    }
}

/// Renders a frame to a self-contained monospace SVG.
pub struct SvgExporter;

impl SvgExporter {
    pub fn render(screen: &ScreenSnapshot) -> String {
        Self::render_grid(screen, 8, 17, 32, true)
    }

    /// Renders the cells without the outer window chrome.
    pub fn render_frame(screen: &ScreenSnapshot) -> String {
        Self::render_grid(screen, 9, 19, 12, false)
    }

    fn render_grid(screen: &ScreenSnapshot, cell_width: usize, cell_height: usize, top: usize, chrome: bool) -> String {
        let (width, height) = (screen.columns * cell_width + 24, screen.rows * cell_height + top + if chrome { 10 } else { 12 });
        let fallback_bg = if chrome { [32, 33, 37] } else { [22, 23, 26] };
        let canvas_rgb = if chrome { fallback_bg } else { dominant_background(screen).unwrap_or(fallback_bg) };
        let background = rgb_spec(Some(canvas_rgb));
        let mut output = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}"><rect width="{width}" height="{height}" fill="{background}"/>"#
        );
        if chrome {
            let _ = write!(output, r##"<path d="M0 24H{width}" stroke="#41434a"/>"##);
        }
        // Coalesce contiguous same-color cell backgrounds per row to eliminate subpixel seams when scaling.
        output.push_str(r#"<g shape-rendering="crispEdges">"#);
        for row in 0..screen.rows {
            let y = top + row * cell_height;
            let mut col = 0;
            while col < screen.columns {
                let Some(bg) = effective_background(screen, col, row) else {
                    col += 1;
                    continue;
                };
                let start = col;
                col += 1;
                while col < screen.columns && effective_background(screen, col, row) == Some(bg) {
                    col += 1;
                }
                if bg == canvas_rgb {
                    continue;
                }
                let x = 12 + start * cell_width;
                let run_width = (col - start) * cell_width;
                let _ = write!(
                    output,
                    "<rect x=\"{x}\" y=\"{y}\" width=\"{run_width}\" height=\"{cell_height}\" fill=\"{}\"/>",
                    rgb_spec(Some(bg))
                );
            }
        }
        output.push_str("</g>");
        let font_size = if chrome { 13 } else { 14 };
        let _ = write!(output, r#"<g font-family="Menlo, Hiragino Sans GB, monospace" font-size="{font_size}" xml:space="preserve">"#);
        for row in 0..screen.rows {
            for col in 0..screen.columns {
                let Some(cell) = screen.cell(col, row) else { continue };
                if cell.continuation {
                    continue;
                }
                let x = 12 + col * cell_width;
                let y = top + row * cell_height;
                let (foreground, background) = if cell.attributes & cell::REVERSE != 0 {
                    (cell.background.or(Some([32, 33, 37])), cell.foreground.or(Some([229, 231, 235])))
                } else {
                    (cell.foreground, cell.background)
                };
                if cell.grapheme == " " || cell.grapheme.is_empty() {
                    continue;
                }
                let mut foreground = foreground.unwrap_or([229, 231, 235]);
                if cell.attributes & cell::DIM != 0 {
                    let background = background.unwrap_or(canvas_rgb);
                    foreground = std::array::from_fn(|i| (0.64 * f32::from(foreground[i]) + 0.36 * f32::from(background[i])).round() as u8);
                }
                let foreground = rgb_spec(Some(foreground));
                if glyph::draw(&mut output, &cell.grapheme, x, y, cell_width, cell_height, &foreground) {
                    continue;
                }
                let weight = if cell.attributes & cell::BOLD != 0 { "bold" } else { "normal" };
                let style = if cell.attributes & cell::ITALIC != 0 { "italic" } else { "normal" };
                let underlined = if cell.attributes & cell::UNDERLINE != 0 { "underline" } else { "none" };
                let _ = write!(
                    output,
                    "<text x=\"{x}\" y=\"{}\" fill=\"{}\" font-weight=\"{weight}\" font-style=\"{style}\" text-decoration=\"{underlined}\">",
                    y + font_size,
                    foreground
                );
                for ch in cell.grapheme.chars() {
                    match ch {
                        '&' => output.push_str("&amp;"),
                        '<' => output.push_str("&lt;"),
                        '>' => output.push_str("&gt;"),
                        c if !c.is_control() && c != '\u{fffe}' && c != '\u{ffff}' => output.push(c),
                        _ => {}
                    }
                }
                output.push_str("</text>");
            }
        }
        output.push_str("</g></svg>");
        output
    }
}

fn effective_background(screen: &ScreenSnapshot, col: usize, row: usize) -> Option<[u8; 3]> {
    let cell = screen.cell(col, row)?;
    let cell = if cell.continuation && col > 0 { screen.cell(col - 1, row).unwrap_or(cell) } else { cell };
    if cell.attributes & cell::REVERSE != 0 { cell.foreground.or(Some([229, 231, 235])) } else { cell.background }
}

fn dominant_background(screen: &ScreenSnapshot) -> Option<[u8; 3]> {
    let mut counts: Vec<([u8; 3], usize)> = Vec::new();
    for row in 0..screen.rows {
        for col in 0..screen.columns {
            let Some(bg) = effective_background(screen, col, row) else { continue };
            if let Some((_, count)) = counts.iter_mut().find(|(color, _)| *color == bg) {
                *count += 1;
            } else {
                counts.push((bg, 1));
            }
        }
    }
    counts.into_iter().max_by_key(|&(_, count)| count).map(|(color, _)| color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SnapshotCell;

    #[test]
    fn adjacent_lines_reach_cell_edges_without_font_metrics() {
        let cells = ["│", "▀", "│", "▎", "╰", "─"]
            .into_iter()
            .map(|grapheme| SnapshotCell {
                grapheme: grapheme.to_owned(),
                foreground: Some([200, 205, 210]),
                background: Some([30, 31, 34]),
                attributes: 0,
                continuation: false,
            })
            .collect();
        let frame = ScreenSnapshot::from_cells(2, 3, cells).unwrap();
        let svg = SvgExporter::render_frame(&frame);
        for row in [12, 31] {
            assert!(svg.contains(&format!("translate(12 {row})\" fill=\"#c8cdd2\"><rect x=\"4\" y=\"0\" width=\"1\" height=\"19\"")));
        }
        assert!(svg.contains(r#"width="9" height="9.5""#));
        assert!(svg.contains(r#"width="2.25" height="19""#));
        assert!(svg.contains(r#"<path d="M4.5 0V6.5Q4.5 9.5 7.5 9.5H9""#));
        assert!(svg.contains(r#"width="9" height="1""#));
        assert!(!svg.contains("<text "));
    }

    #[test]
    fn render_frame_adopts_light_canvas_and_coalesces_background_runs() {
        let light = [244, 239, 230];
        let surface = [251, 248, 243];
        let cells = [light, light, light, surface, surface, light]
            .into_iter()
            .map(|bg| SnapshotCell {
                grapheme: " ".to_owned(),
                foreground: Some([28, 27, 24]),
                background: Some(bg),
                attributes: 0,
                continuation: false,
            })
            .collect();
        let frame = ScreenSnapshot::from_cells(3, 2, cells).unwrap();
        let svg = SvgExporter::render_frame(&frame);
        assert!(svg.contains(r##"<rect width="51" height="62" fill="#f4efe6"/>"##), "{svg}");
        assert!(svg.contains(r##"<rect x="12" y="31" width="18" height="19" fill="#fbf8f3"/>"##), "{svg}");
        assert!(!svg.contains(r##"fill="#16171a""##), "{svg}");
    }
}
