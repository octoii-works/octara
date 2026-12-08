//! Markdown into blocks: pulldown-cmark's events built into a tree of blocks with inline styles
//! as ranges, and where each top-level block starts (where a growing source parses again).

use pulldown_cmark::Options;
use std::ops::Range;
#[cfg(feature = "math")]
use std::sync::Arc;

mod builder;
mod extension;

pub(super) use builder::parse_preview;
mod spoiler;
#[cfg(test)]
mod tests;

/// Parsing extensions and how soft line breaks appear in the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParseOptions {
    pub tables: bool,
    pub strikethrough: bool,
    pub tasklists: bool,
    pub gfm_alerts: bool,
    pub math: bool,
    pub hard_breaks: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self { tables: true, strikethrough: true, tasklists: true, gfm_alerts: true, math: true, hard_breaks: false }
    }
}

impl ParseOptions {
    fn parser_options(self) -> Options {
        let mut options = Options::ENABLE_FOOTNOTES;
        options.set(Options::ENABLE_TABLES, self.tables);
        options.set(Options::ENABLE_STRIKETHROUGH, self.strikethrough);
        options.set(Options::ENABLE_TASKLISTS, self.tasklists);
        options.set(Options::ENABLE_GFM, self.gfm_alerts);
        options.set(Options::ENABLE_MATH, self.math);
        options
    }
}

/// A block with its byte range in the original Markdown source.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub source: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Paragraph(Inline),
    Heading(u8, Inline),
    /// A code block with the language, complete info string, and text without the final line break.
    Code {
        lang: String,
        info: String,
        text: String,
        is_complete: bool,
    },
    List {
        start: Option<u64>,
        tight: bool,
        items: Vec<Item>,
    },
    Quote {
        callout: Option<CalloutKind>,
        blocks: Vec<Block>,
    },
    Rule,
    Table {
        align: Vec<Align>,
        head: Vec<Inline>,
        rows: Vec<Vec<Inline>>,
    },
    Image {
        url: String,
        alt: String,
        title: String,
    },
    Math {
        tex: String,
        is_complete: bool,
    },
    Directive {
        name: String,
        attrs: Vec<(String, String)>,
        body: String,
        is_complete: bool,
    },
    Video {
        src: String,
        poster: Option<String>,
    },
    Spoiler(Inline),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CalloutKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// A task item's box: checked or not.
    pub task: Option<bool>,
    /// The three bytes of the task marker in the original source.
    pub task_source: Option<Range<usize>>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// Text with styled ranges (byte offsets into `text`; they may nest and overlap).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inline {
    pub text: String,
    pub styles: Vec<(Range<usize>, Style)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Style {
    Strong,
    Emphasis,
    Strike,
    Code,
    Link(String),
    Image {
        url: String,
        title: String,
    },
    Math,
    /// Math with a source spelling that cannot be recovered from the normalized text.
    #[cfg(feature = "math")]
    MathSource {
        source: Arc<str>,
        display: bool,
        is_complete: bool,
    },
    FootnoteRef,
    Spoiler,
}

impl Style {
    pub(crate) fn is_math(&self) -> bool {
        match self {
            Self::Math => true,
            #[cfg(feature = "math")]
            Self::MathSource { .. } => true,
            _ => false,
        }
    }
}

/// Where the last inline run of a parse is: how far a repair of the source's end may reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    /// A paragraph or a list item's text: until a blank line.
    Para,
    /// A heading: its line.
    Line,
    /// A table cell: to the next `|` or the line's end.
    Cell,
}

/// A parse: the top-level blocks, the line each starts on, and what a repair of the source's end
/// needs (the last inline run, the source ranges shown as text).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Parsed {
    pub blocks: Vec<Block>,
    /// The start of each top-level block's first line.
    pub starts: Vec<usize>,
    /// The last block's inline run, if the source ends in one: its start and scope.
    pub tail: Option<(usize, Scope)>,
    /// The source ends in an opaque block where inline repairs do not apply.
    pub opaque_tail: bool,
    /// Source ranges drawn as text (to check a repair shows no marker).
    pub shown: Vec<Range<usize>>,
    /// Recognized math spans that the repair must scan as a single unit.
    pub math: Vec<Range<usize>>,
    /// Complete links and images that need no inline repair.
    pub links: Vec<Range<usize>>,
    /// Raw delimiter ranges omitted when rendering spoilers.
    pub spoiler_markers: Vec<Range<usize>>,
}

/// Parses `src` whole; offsets are `src`'s plus `base`.
pub(crate) fn parse(src: &str, base: usize, options: ParseOptions) -> Parsed {
    let mut out = parse_preview(src, options, None, src.len());
    if base > 0 {
        out.shift(base);
    }
    out
}

impl Parsed {
    /// Moves every offset by `by` (a parse of a source's tail).
    pub(crate) fn shift(&mut self, by: usize) {
        adjust_ranges(&mut self.blocks, |r| r.start + by..r.end + by);
        self.starts.iter_mut().for_each(|s| *s += by);
        if let Some((at, _)) = &mut self.tail {
            *at += by;
        }
        self.shown
            .iter_mut()
            .chain(&mut self.math)
            .chain(&mut self.links)
            .chain(&mut self.spoiler_markers)
            .for_each(|r| *r = r.start + by..r.end + by);
    }

    pub(super) fn clamp_to_source(&mut self, end: usize) {
        adjust_ranges(&mut self.blocks, |r| r.start.min(end)..r.end.min(end));
    }
}

fn adjust_ranges(blocks: &mut [Block], adjust: impl Fn(Range<usize>) -> Range<usize> + Copy) {
    for block in blocks {
        block.source = adjust(block.source.clone());
        match &mut block.kind {
            Kind::List { items, .. } => {
                for item in items {
                    if let Some(range) = &mut item.task_source {
                        *range = adjust(range.clone());
                    }
                    adjust_ranges(&mut item.blocks, adjust);
                }
            }
            Kind::Quote { blocks, .. } => adjust_ranges(blocks, adjust),
            _ => {}
        }
    }
}

pub(crate) fn line_start(src: &str, at: usize) -> usize {
    memchr::memrchr2(b'\r', b'\n', &src.as_bytes()[..at]).map_or(0, |i| i + 1)
}
