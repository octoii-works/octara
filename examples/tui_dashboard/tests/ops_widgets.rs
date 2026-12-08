use octara::{
    StateList,
    prelude::*,
    tui::{ClipboardOutcome, ClipboardSink, TuiClipboardKey},
};
use octara_host_tui::{
    Capabilities, TuiOptions,
    testing::{ScreenSnapshot, SnapshotCell, TestHarness},
};
use octara_tui::{
    ApprovalDecision, ColumnSize, DataColumn, KeyValue, LogDetails, LogEntry, LogLevel, TuiTheme, approval_bar, data_table, filter_bar,
    log_viewer,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn screen(harness: &TestHarness) -> String {
    harness.snapshot().unwrap().plain_text()
}

fn text_position(frame: &str, text: &str) -> (usize, usize) {
    frame
        .lines()
        .enumerate()
        .find_map(|(row, line)| line.split_once(text).map(|(prefix, _)| (prefix.chars().count(), row)))
        .unwrap_or_else(|| panic!("could not find {text:?} in:\n{frame}"))
}

fn cell_at_text<'a>(snapshot: &'a ScreenSnapshot, text: &str) -> &'a SnapshotCell {
    let (col, row) = text_position(&snapshot.plain_text(), text);
    snapshot.cell(col, row).unwrap()
}

fn rgb_channels(color: Color) -> Option<[u8; 3]> {
    let [r, g, b, _] = color.to_rgba8().to_u8_array();
    Some([r, g, b])
}

fn click_text(harness: &mut TestHarness, text: &str) {
    let (col, row) = text_position(&screen(harness), text);
    harness.click(col, row).unwrap();
}

fn append(harness: &mut TestHarness, rows: StateList<usize, LogEntry>, key: usize, message: &str) {
    harness
        .session_mut()
        .app_mut()
        .update(|write| {
            write.push_row(rows, key, LogEntry::new(LogLevel::Info, message));
        })
        .unwrap();
}

#[test]
fn approval_buttons_show_keycaps_and_route_shortcuts_and_semantic_decisions() {
    let decisions = Rc::new(RefCell::new(Vec::new()));
    let output = decisions.clone();
    let caps = Capabilities { reported_scheme: Some(ColorScheme::Dark), ..Capabilities::default() };
    let mut harness = TestHarness::new(TuiOptions::default(), caps, (54, 6), move |_| {
        approval_bar("Apply these changes?", move |_, decision| output.borrow_mut().push(decision))
    })
    .unwrap();
    let theme = TuiTheme::for_scheme(ColorScheme::Dark);
    let frame = harness.snapshot().unwrap();
    let snapshot = harness.session_mut().semantic_snapshot().unwrap();
    let region = snapshot.nodes.iter().find(|node| node.label.as_deref() == Some("Approval required")).unwrap();
    assert_eq!(region.role, SemanticRole::Region);
    assert!(region.actions.iter().any(|action| action.name == "decide"));
    assert_eq!(cell_at_text(&frame, "▎").foreground, rgb_channels(theme.warning));
    for (shortcut, label, key_tint, label_tint, surface) in [
        ('y', "Approve once", theme.accent_foreground, theme.accent_foreground, theme.accent_surface),
        ('a', "Always approve", theme.accent, theme.primary, theme.elevated),
        ('n', "Deny", theme.danger, theme.danger, theme.elevated),
    ] {
        assert!(snapshot.nodes.iter().any(|node| node.role == SemanticRole::Button && node.label.as_deref() == Some(label)));
        let key = cell_at_text(&frame, &format!("{shortcut} {label}"));
        let label = cell_at_text(&frame, label);
        assert_eq!(key.foreground, rgb_channels(key_tint));
        assert_eq!(label.foreground, rgb_channels(label_tint));
        assert_eq!(label.background, rgb_channels(surface));
        assert_eq!(key.attributes & 1, 1); // Terminal bold bit.
        assert_eq!(label.attributes & 1, 0);
    }

    let expected = [ApprovalDecision::ApproveOnce, ApprovalDecision::ApproveAlways, ApprovalDecision::Deny];
    harness.input(b"\tyan").unwrap();
    assert_eq!(*decisions.borrow(), expected);
    decisions.borrow_mut().clear();
    for value in ["approve_once", "approve_always", "deny"] {
        let action = SemanticAction::Invoke { command: "decide".into(), args: Some(value.into()) };
        assert!(harness.session_mut().dispatch_semantic(region.target, action).unwrap().handled);
    }
    assert_eq!(*decisions.borrow(), expected);
}

#[test]
fn table_cell_tint_tracks_text_and_restores_the_inherited_foreground() {
    let rows = Rc::new(Cell::new(None));
    let source = rows.clone();
    let caps = Capabilities { reported_scheme: Some(ColorScheme::Dark), ..Capabilities::default() };
    let mut harness = TestHarness::new(TuiOptions::default(), caps, (40, 5), move |build| {
        let rows = build.list_from([(0, vec!["Running".into()])]);
        source.set(Some(rows));
        let selection = build.signal(None);
        let column = DataColumn::new("State", ColumnSize::Fill).cell_tint(|value, theme| (value == "Running").then_some(theme.success));
        data_table(build, "jobs", rows, vec![column], selection).foreground(rgb(0xabcdef))
    })
    .unwrap();
    let theme = TuiTheme::for_scheme(ColorScheme::Dark);
    assert_eq!(cell_at_text(&harness.snapshot().unwrap(), "Running").foreground, rgb_channels(theme.success));
    harness.session_mut().app_mut().update(|write| write.update_row(rows.get().unwrap(), &0, |row| row[0] = "Queued".into())).unwrap();
    assert_eq!(cell_at_text(&harness.snapshot().unwrap(), "Queued").foreground, rgb_channels(rgb(0xabcdef)));
}

#[test]
fn log_viewer_virtualizes_and_follows_a_hundred_thousand_rows() {
    let list = Rc::new(Cell::new(None));
    let initial = 100_001;
    let mut harness = TestHarness::new(TuiOptions::default(), Capabilities::default(), (64, 12), {
        let list = list.clone();
        move |build| {
            let rows = build.list_from((0..initial).map(|key| (key, LogEntry::new(LogLevel::Info, format!("record {key}")))));
            list.set(Some(rows));
            log_viewer(build, "logs", rows)
        }
    })
    .unwrap();
    let rows = list.get().unwrap();
    let session = harness.session_mut();
    let window = session.window();
    session.app_mut().update_surface(window, |write| write.focus("logs")).unwrap();
    let tree = session.app().surface(window).unwrap().runtime().tree();
    let port = tree.test_ids("logs")[0];
    assert!(tree.children(port).len() < 50);
    assert!(screen(&harness).contains("record 100000"), "{}", screen(&harness));

    append(&mut harness, rows, initial, "first live append");
    assert!(screen(&harness).contains("first live append"), "{}", screen(&harness));
    harness.input(b"\x1b[5~").unwrap();
    let history = screen(&harness);
    assert!(!history.contains("first live append"), "{history}");
    append(&mut harness, rows, initial + 1, "append while reading history");
    assert_eq!(screen(&harness), history);

    harness.input(b" \x1b[F").unwrap();
    let paused = harness.snapshot().unwrap();
    let theme = TuiTheme::for_scheme(Capabilities::default().scheme());
    assert_eq!(cell_at_text(&paused, "○ Paused").foreground, rgb_channels(theme.muted));
    assert!(screen(&harness).contains("append while reading history"), "{}", screen(&harness));
    append(&mut harness, rows, initial + 2, "append while paused");
    assert!(!screen(&harness).contains("append while paused"), "{}", screen(&harness));
    harness.input(b" ").unwrap();
    assert!(screen(&harness).contains("append while paused"), "{}", screen(&harness));
    append(&mut harness, rows, initial + 3, "second live append");
    assert!(screen(&harness).contains("second live append"), "{}", screen(&harness));
    harness.input(b"/").unwrap();
    harness.paste("record 25000").unwrap();
    let filtered = screen(&harness);
    assert!(filtered.contains("record 25000"), "{filtered}");
    assert!(!filtered.contains("second live append"), "{filtered}");
}

#[test]
fn log_semantics_filters_the_same_virtual_rows_as_the_keyboard() {
    let mut harness = TestHarness::new(TuiOptions::default(), Capabilities::default(), (44, 7), |build| {
        let rows = build.list_from([(0, LogEntry::new(LogLevel::Warn, "Timed out")), (1, LogEntry::new(LogLevel::Info, "Ready"))]);
        log_viewer(build, "worker-log", rows)
    })
    .unwrap();
    let session = harness.session_mut();
    let snapshot = session.semantic_snapshot().unwrap();
    let port = snapshot.nodes.iter().find(|node| node.key.as_deref() == Some("worker-log")).unwrap();
    let field = snapshot.nodes.iter().find(|node| node.key.as_deref() == Some("worker-log-filter")).unwrap();
    assert_eq!(field.role, SemanticRole::Input);
    assert_eq!(port.data.as_ref().unwrap()["matching"], 2);
    let action = SemanticAction::Invoke { command: "filter".into(), args: Some("Timed out".into()) };
    assert!(session.dispatch_semantic(port.target, action).unwrap().handled);
    let filtered = session.semantic_snapshot().unwrap();
    let port = filtered.nodes.iter().find(|node| node.target == port.target).unwrap();
    assert_eq!(port.data.as_ref().unwrap()["matching"], 1);
    assert!(screen(&harness).contains("Timed out"));
    assert!(!screen(&harness).contains("Ready"));
}

struct Clipboard(Rc<RefCell<Vec<String>>>);

impl ClipboardSink for Clipboard {
    fn copy(&self, text: &str) -> ClipboardOutcome {
        self.0.borrow_mut().push(text.to_owned());
        ClipboardOutcome::Confirmed
    }
}

#[test]
fn log_viewer_filters_expands_details_and_copies_full_values() {
    let copied = Rc::new(RefCell::new(Vec::new()));
    let full_value = "https://example.test/builds/with-a-url-longer-than-the-terminal-value-column";
    let mut harness = TestHarness::new(TuiOptions::default(), Capabilities::default(), (52, 10), {
        let copied = copied.clone();
        move |build| {
            build.provide_env::<TuiClipboardKey>(Rc::new(Clipboard(copied)));
            let rows = build.list_from([
                (
                    0,
                    LogEntry::new(LogLevel::Warn, "Worker stalled").with_details(LogDetails::Fields(
                        [KeyValue::new("job", "refresh-42"), KeyValue::new("endpoint", full_value)].into(),
                    )),
                ),
                (1, LogEntry::new(LogLevel::Info, "Worker started").with_details(LogDetails::Json("{\n  \"state\": \"ready\"\n}".into()))),
            ]);
            log_viewer(build, "logs", rows)
        }
    })
    .unwrap();
    let window = harness.session().window();
    harness.session_mut().app_mut().update_surface(window, |write| write.focus("logs")).unwrap();
    harness.input(b"/worker stalled").unwrap();
    let filtered = screen(&harness);
    assert!(filtered.contains("Worker stalled"), "{filtered}");
    assert!(!filtered.contains("Worker started"), "{filtered}");
    assert!(filtered.contains("Live"), "{filtered}");
    harness.input(b"\x1b").unwrap();
    harness.expire_escape().unwrap();
    let tree = harness.session().app().surface(window).unwrap().runtime().tree();
    assert_eq!(tree.focus(), Some(tree.test_ids("logs")[0]));

    click_text(&mut harness, "Worker stalled");
    let details = screen(&harness);
    assert!(details.contains("refresh-42"), "{details}");
    let column = |value| details.lines().find_map(|line| line.find(value)).unwrap();
    assert_eq!(column("refresh-42"), column("https://"));
    click_text(&mut harness, "https://");
    assert_eq!(*copied.borrow(), [full_value]);

    harness.session_mut().app_mut().update_surface(window, |write| write.focus("logs")).unwrap();
    harness.input(b"/\x01\x7f").unwrap();
    harness.input(b"\x1b").unwrap();
    harness.expire_escape().unwrap();
    click_text(&mut harness, "INF");
    click_text(&mut harness, "Worker started");
    let details = screen(&harness);
    assert!(!details.contains("Worker stalled"), "{details}");
    assert!(details.contains("\"state\": \"ready\""), "{details}");
}

#[test]
fn filter_bar_binds_its_shortcut_and_keeps_the_query_on_enter() {
    let mut harness = TestHarness::new(TuiOptions::default(), Capabilities::default(), (40, 4), |build| {
        let query = build.signal(String::new());
        let filter = filter_bar("results", query);
        vstack()
            .child(filter.view())
            .child(filter.bind_content(text(move |read: &mut ReadCx<'_>| format!("Results for {}", read.get(query))).autofocus()))
    })
    .unwrap();
    harness.input(b"/status/failed\r").unwrap();
    assert!(screen(&harness).contains("Results for status/failed"), "{}", screen(&harness));
    let session = harness.session();
    let tree = session.app().surface(session.window()).unwrap().runtime().tree();
    assert_eq!(tree.focus(), Some(tree.test_ids("results")[0]));
}
