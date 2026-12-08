//! Document projection through the same public store used by incremental renderers.

use octara_markdown::{DocumentCache, DocumentPrefetch, DocumentStore, Kind, MarkdownTheme, ParseOptions, StreamingFilter, Style};
use std::sync::Arc;

fn profile() -> DocumentPrefetch {
    DocumentPrefetch::new(DocumentCache::default(), MarkdownTheme::default(), ParseOptions::default())
}

#[test]
fn multi_megabyte_paragraph_stream_keeps_its_prefix_and_finalizes_the_authored_text() {
    const PREFIX: &str = "## Completed heading\n\n";
    const PAYLOAD_BYTES: usize = 4 * 1024 * 1024;
    const CHUNKS: usize = 4;
    let profile = profile();
    let mut store = profile.streaming_store(StreamingFilter::default());
    let mut source = PREFIX.to_owned();
    let fragment = "word with 😀. ";
    let chunk = fragment.repeat(PAYLOAD_BYTES / CHUNKS / fragment.len());
    source.push_str(&chunk);
    let initial = store.update(&source, false);
    let heading = &initial.blocks()[0];

    for _ in 1..CHUNKS - 1 {
        source.push_str(&chunk);
        let preview = store.update(&source, false);
        assert_eq!(preview.source().len(), source.len());
        assert!(Arc::ptr_eq(heading, &preview.blocks()[0]));
    }
    source.push_str(&chunk);
    assert_eq!(source.len() - PREFIX.len(), PAYLOAD_BYTES);

    source.push_str("**unfinished");
    let preview = store.update(&source, false);
    assert!(preview.source() == source, "the preview must retain the full authored source");
    let Kind::Paragraph(paragraph) = &preview.blocks()[1].kind else { panic!("expected a live paragraph") };
    assert!(paragraph.text.ends_with(" unfinished"));
    assert_eq!(paragraph.styles, [(PAYLOAD_BYTES..PAYLOAD_BYTES + "unfinished".len(), Style::Strong)]);

    let finalized = store.update(&source, true);
    assert!(Arc::ptr_eq(heading, &finalized.blocks()[0]));
    assert!(finalized.source() == source, "finalization must retain the full authored source");
    let mut fresh = DocumentStore::default();
    fresh.update(&source);
    assert!(finalized.blocks() == fresh.blocks(), "the final projection should match a fresh parse");
    let Kind::Paragraph(paragraph) = &finalized.blocks()[1].kind else { panic!("expected a finalized paragraph") };
    assert!(paragraph.text.ends_with(" **unfinished"));

    drop(store);
    assert_eq!(initial.source().len(), PREFIX.len() + chunk.len());
    let remounted = profile.cached_document(&source).expect("a cached final projection");
    assert!(Arc::ptr_eq(&finalized.blocks()[1], &remounted.blocks()[1]));
}

#[test]
fn long_code_stream_preserves_lines_and_the_completed_prefix_when_the_fence_closes() {
    const PREFIX: &str = "Completed paragraph\n\n```rust\n";
    let profile = profile();
    let mut store = profile.streaming_store(StreamingFilter::default());
    let mut source = format!("{PREFIX}let first = 0;\n");
    let initial = store.update(&source, false);
    let paragraph = &initial.blocks()[0];

    for index in 1..=32 {
        let line = format!("let item_{index:02} = {index}; // one batch of streamed code\n");
        source.push_str(&line.repeat(90));
        let preview = store.update(&source, false);
        let [stable, code] = preview.blocks() else { panic!("expected one paragraph and one code block") };
        assert!(Arc::ptr_eq(paragraph, stable));
        let Kind::Code { text, is_complete, .. } = &code.kind else { panic!("expected an open code fence") };
        assert!(!is_complete);
        assert!(text == source[PREFIX.len()..].trim_end_matches('\n'), "code content differed after chunk {index}");
    }

    let end_of_code = source.len() - 1;
    source.push_str("```\n");
    let finalized = store.update(&source, true);
    let [stable, code] = finalized.blocks() else { panic!("expected one paragraph and one code block") };
    assert!(Arc::ptr_eq(paragraph, stable));
    let Kind::Code { lang, text, is_complete, .. } = &code.kind else { panic!("expected a closed code fence") };
    assert!(is_complete);
    assert_eq!(lang, "rust");
    assert!(text == &source[PREFIX.len()..end_of_code], "closing the fence should preserve every code line");
    assert_eq!(finalized.source(), source);
}

#[test]
fn cached_rows_preserve_a_leading_reference_definition_for_cross_block_copy() {
    const SOURCE: &str = "[ref]: /target\n\n**First**\n\n[Second][ref]";
    let document = profile().document(SOURCE);
    assert_eq!(document.blocks().len(), 2);
    let first = document.block(0).unwrap();
    let second = document.block(1).unwrap();
    assert_eq!(first.row_text().text, "First");
    assert_eq!(second.row_text().text, "Second");
    assert_eq!([first.source_segment(), second.source_segment()].concat(), SOURCE);
    let Kind::Paragraph(link) = &second.ast().kind else { panic!("expected a link in the second paragraph") };
    assert_eq!(link.styles, [(0.."Second".len(), Style::Link("/target".into()))]);
}
