use octara::{EditorEvent, EditorSession, HostReply, Input, InteractionEvent, NodeId, SurfaceRuntime, TextEdit, prelude::*};
use octara_inspect::HeadlessDriver;
use octara_projects::{Options, model::SEED_TASK_COUNT, store::Store};
use std::time::Duration;

struct Workspace {
    driver: HeadlessDriver,
    window: SurfaceId,
}

impl Workspace {
    fn mount(options: Options, viewport: SurfaceViewport) -> Self {
        let mut driver = HeadlessDriver::default();
        let mut window_options = octara_projects::window_options();
        window_options.viewport = viewport;
        let window = driver.app_mut().open_surface(window_options, move |b| octara_projects::root(b, options)).unwrap();
        Self { driver, window }
    }

    fn default() -> Self {
        Self::mount(Options::default(), octara_projects::window_options().viewport)
    }

    fn runtime(&self) -> &SurfaceRuntime {
        self.driver.app().runtime().surface(self.window).unwrap()
    }

    fn node(&self, id: &str) -> NodeId {
        let matches = self.runtime().tree().test_ids(id);
        assert_eq!(matches.len(), 1, "{id}");
        matches[0]
    }

    fn shown(&self, id: &str) -> bool {
        self.runtime().tree().test_ids(id).iter().any(|&node| self.runtime().tree().is_shown(node))
    }

    fn rect(&mut self, id: &str) -> Rect {
        let node = self.node(id);
        self.driver.with_sampled_frame(self.window, |frame| frame.visual_bounds(node)).unwrap().unwrap()
    }

    fn text(&self, id: &str) -> &str {
        self.runtime().tree().text(self.node(id)).unwrap().text.as_ref()
    }

    fn press(&mut self, id: &str) {
        let target = self.runtime().tree().guard(self.node(id));
        let receipt =
            self.driver.dispatch(self.window, Input::Host(HostReply::SemanticAction { target, action: SemanticAction::Activate }));
        assert!(receipt.unwrap().handled, "Could not activate {id}");
        self.settle();
    }

    fn edit(&mut self, id: &str, text: &str) {
        self.driver.app_mut().update_surface(self.window, |w| w.focus(id)).unwrap();
        let session = EditorSession::active(self.runtime().tree()).expect("focused editor");
        let event = EditorEvent::Edit {
            session: session.id(),
            expected_rev: session.editor().document_rev(),
            edit: TextEdit::Insert { text: text.into(), replacement: Some(0..session.editor().value().len()) },
        };
        assert!(self.driver.dispatch(self.window, Input::Editor(event)).unwrap().handled);
        self.settle();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.driver.dispatch(self.window, Input::Interaction(InteractionEvent::Key(KeyEvent::new(key, modifiers)))).unwrap();
        self.settle();
    }

    fn scroll_to(&mut self, id: &str, offset: f32) {
        let node = self.node(id);
        self.driver.app_mut().update_surface(self.window, |w| w.scroll_to(node, Vec2::new(0.0, offset))).unwrap();
        self.settle();
    }

    fn scroll_offset(&self, id: &str) -> f32 {
        let node = self.node(id);
        self.runtime().tree().scroll(node).unwrap_or_else(|| panic!("{id} is not a scrollport")).offset.y
    }

    fn viewport(&mut self, viewport: SurfaceViewport) {
        self.driver.dispatch(self.window, Input::Host(HostReply::ViewportChanged(viewport))).unwrap();
        self.settle();
    }

    fn settle(&mut self) {
        let now = self.driver.app().runtime().now();
        self.driver.advance_to(now + Duration::from_millis(450)).unwrap();
    }
}

#[test]
fn create_validates_and_completion_undo_persists() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("workspace.json");
    let store = Store::new(path.clone());
    let mut ui = Workspace::mount(Options { store: Some(store), ..Default::default() }, octara_projects::window_options().viewport);
    ui.press("projects-new-task");
    assert!(ui.shown("projects-create-dialog"));
    ui.press("projects-create-submit");
    assert!(ui.shown("projects-create-dialog"));
    assert_eq!(ui.text("projects-create-title-error"), "Enter a task title.");
    assert_eq!(ui.text("projects-result-count"), "1200 tasks");
    ui.edit("projects-create-title", "Review the empty state");
    ui.press("projects-create-submit");
    assert!(!ui.shown("projects-create-dialog"));

    let expected_id = SEED_TASK_COUNT as u64 + 1;
    let checkbox = format!("projects-complete-{expected_id}");
    let snapshot = || Store::new(path.clone()).load().unwrap();
    assert_eq!(snapshot().tasks.iter().find(|task| task.id == expected_id).unwrap().title, "Review the empty state");
    assert_eq!(ui.text("projects-result-count"), "1201 tasks");
    ui.press(&checkbox);
    assert!(snapshot().tasks.iter().find(|task| task.id == expected_id).unwrap().done);
    ui.press("projects-undo");
    assert!(!snapshot().tasks.iter().find(|task| task.id == expected_id).unwrap().done);
}

#[test]
fn virtual_navigation_and_filters_use_the_entire_workspace() {
    let mut ui = Workspace::default();
    assert_eq!(ui.text("projects-result-count"), "1200 tasks");
    assert!(ui.shown("projects-task-1"));
    assert!(!ui.shown("projects-task-1200"));
    ui.driver.app_mut().update_surface(ui.window, |w| w.focus("projects-task-1")).unwrap();
    ui.key(Key::End, Modifiers::empty());
    assert!(ui.shown("projects-task-1200"));
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-task-1200")));
    assert!(!ui.shown("projects-task-1"));
    ui.key(Key::Home, Modifiers::empty());
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-task-1")));
    ui.key(Key::Down, Modifiers::empty());
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-task-2")));
    ui.key(Key::Up, Modifiers::empty());
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-task-1")));

    ui.edit("projects-search", "Design the project overview");
    assert_eq!(ui.text("projects-result-count"), "1 task");
    ui.press("projects-status-option-done");
    assert_eq!(ui.text("projects-result-count"), "0 tasks");
    ui.press("projects-status-option-active");
    assert!(ui.shown("projects-task-1"));
    ui.press("projects-filters");
    assert!(ui.shown("projects-reset-filters"));
    ui.press("projects-filter-done");
}

#[test]
fn editor_and_scroll_are_retained_across_fold_postures() {
    let mut flat = SurfaceViewport::new(Size::new(951.0, 800.0), 3.0);
    flat.horizontal_size_class = Some(SizeClass::Regular);
    let mut ui = Workspace::mount(Options::default(), flat.clone());
    let sidebar = ui.node("projects-sidebar");
    let list = ui.node("projects-task-list");
    let editor = ui.node("projects-comment");
    ui.press("projects-task-1");
    ui.edit("projects-comment", "Draft from the unfolded screen");
    ui.scroll_to("projects-task-list", 600.0);
    let offset = ui.scroll_offset("projects-task-list");
    assert_eq!(offset, 600.0);

    let mut closed = flat.clone();
    closed.size = Size::new(430.0, 860.0);
    closed.horizontal_size_class = Some(SizeClass::Compact);
    closed.fold = Some(DisplayFold {
        orientation: Orientation::Vertical,
        bounds: Rect::new(214.0, 0.0, 2.0, 860.0),
        margins: InsetRect::default(),
        state: FoldState::Closed,
    });
    ui.viewport(closed);
    assert!(!ui.shown("projects-sidebar"));
    assert!(!ui.shown("projects-task-list"));
    assert!(ui.shown("projects-comment"));
    assert_eq!(ui.node("projects-comment"), editor);
    ui.press("projects-detail-back");
    assert!(ui.shown("projects-task-list"));
    assert_eq!(ui.node("projects-task-list"), list);
    assert_eq!(ui.scroll_offset("projects-task-list"), offset);

    let mut book = flat.clone();
    book.fold = Some(DisplayFold {
        orientation: Orientation::Vertical,
        bounds: Rect::new(447.0, 0.0, 48.0, 800.0),
        margins: InsetRect { left: 5.0, right: 5.0, ..Default::default() },
        state: FoldState::HalfOpened,
    });
    ui.viewport(book);
    assert_eq!(ui.node("projects-sidebar"), sidebar);
    assert_eq!(ui.node("projects-task-list"), list);
    let left = ui.rect("projects-sidebar");
    let right = ui.rect("projects-workspace");
    let list_pane = ui.rect("projects-list-pane");
    assert!((left.right() - 447.0).abs() < 0.05, "{left:?}");
    assert!((right.x - 495.0).abs() < 0.05, "{right:?}");
    assert!(ui.shown("projects-list-pane") && (list_pane.x - right.x).abs() < 0.05, "{list_pane:?} within {right:?}");

    let mut propped = flat.clone();
    propped.fold = Some(DisplayFold {
        orientation: Orientation::Horizontal,
        bounds: Rect::new(0.0, 365.0, 951.0, 32.0),
        margins: InsetRect::default(),
        state: FoldState::HalfOpened,
    });
    ui.viewport(propped);
    let above = ui.rect("projects-sidebar");
    let below = ui.rect("projects-workspace");
    assert!((above.bottom() - 365.0).abs() < 0.05, "{above:?}");
    assert!((below.y - 397.0).abs() < 0.05, "{below:?}");
    assert_eq!(ui.node("projects-comment"), editor);
    assert_eq!(ui.node("projects-task-list"), list);

    ui.viewport(flat);
    assert_eq!(ui.scroll_offset("projects-task-list"), offset);
    assert_eq!(ui.runtime().tree().editor(editor).unwrap().value(), "Draft from the unfolded screen");
}

#[test]
fn follows_host_appearance_and_uses_busy_during_sync() {
    let mut ui = Workspace::default();
    let row = ui.node("projects-task-1");
    for color_scheme in [ColorScheme::Dark, ColorScheme::Light, ColorScheme::Dark] {
        ui.driver.app_mut().runtime_mut().set_system_preferences(SystemPreferences { color_scheme, ..Default::default() }).unwrap();
        assert_eq!(ui.runtime().tree().theme().scheme, color_scheme);
        assert_eq!(ui.node("projects-task-1"), row);
    }
    ui.press("projects-sync");
    let sync = ui.node("projects-sync");
    assert!(ui.runtime().tree().is_busy(sync));
    assert!(ui.shown("projects-sync-status"));
    ui.settle();
    assert!(!ui.runtime().tree().is_busy(sync));
    assert!(!ui.shown("projects-sync-status"));
}

#[test]
fn context_delete_can_cancel_confirm_and_undo() {
    let mut ui = Workspace::default();
    let open_delete = |ui: &mut Workspace| {
        ui.driver.app_mut().update_surface(ui.window, |w| w.focus("projects-task-1")).unwrap();
        ui.key(Key::F(10), Modifiers::SHIFT);
        ui.press("projects-task-1-action-projects.task.delete.1");
    };
    open_delete(&mut ui);
    assert!(ui.shown("projects-delete-dialog"));
    ui.key(Key::Escape, Modifiers::empty());
    assert!(ui.shown("projects-task-1"));

    open_delete(&mut ui);
    ui.press("projects-delete-confirm");
    assert!(!ui.shown("projects-task-1"));
    ui.press("projects-undo");
    assert!(ui.shown("projects-task-1"));
}

#[test]
fn shortcuts_and_task_links_route_through_the_window() {
    use octara::model::surface::system::{SystemEvent, UrlPayload, UrlSource};

    let mut ui = Workspace::default();
    let platform = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CTRL };
    ui.key(Key::Char('n'), platform);
    assert!(ui.shown("projects-create-dialog"));
    ui.key(Key::Escape, Modifiers::empty());
    assert!(!ui.shown("projects-create-dialog"));
    ui.key(Key::Char('k'), platform);
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-search")));
    ui.key(Key::Char(','), platform);
    assert!(ui.shown("projects-settings-dialog"));
    ui.press("projects-settings-done");

    let url = UrlPayload::new("octara-projects://task/2", UrlSource::Platform).unwrap();
    assert!(ui.driver.app_mut().dispatch_system(Some(ui.window), SystemEvent::OpenUrl(url)).unwrap().handled);
    ui.settle();
    let fixture = octara_projects::model::Workspace::default();
    assert_eq!(ui.text("projects-detail-title"), fixture.tasks[1].title);
}

#[test]
fn batch_completion_is_confirmed_and_can_be_undone() {
    let mut ui = Workspace::default();
    ui.edit("projects-search", "Design the project overview");
    assert_eq!(ui.text("projects-result-count"), "1 task");
    ui.press("projects-filters");
    ui.press("projects-batch-complete");
    assert!(ui.shown("projects-batch-dialog"));
    ui.press("projects-batch-confirm");
    ui.press("projects-status-option-active");
    assert_eq!(ui.text("projects-result-count"), "0 tasks");
    ui.press("projects-undo");
    assert!(ui.shown("projects-task-1"));
}

#[test]
fn task_columns_align_and_state_uses_semantic_colors() {
    let mut viewport = octara_projects::window_options().viewport;
    viewport.scale = 2.0;
    let mut ui = Workspace::mount(Options::default(), viewport);
    for (header, task) in [
        ("projects-result-count", "projects-task-title-1"),
        ("projects-column-priority", "projects-task-priority-1"),
        ("projects-column-owner", "projects-task-owner-1"),
        ("projects-column-due", "projects-task-due-1"),
    ] {
        let (header, task) = (ui.rect(header), ui.rect(task));
        assert!((header.x - task.x).abs() < 0.01, "{header:?} and {task:?}");
    }
    assert_eq!(ui.rect("projects-cycle-progress").h, 2.0);

    let accent = |ui: &Workspace, id: &str, token| {
        let tree = ui.runtime().tree();
        assert_eq!(tree.visual(ui.node(id)).text, tree.theme().get(token), "{id}");
    };
    accent(&ui, "projects-task-priority-1", ColorToken::Warning);
    accent(&ui, "projects-task-priority-3", ColorToken::Danger);
    accent(&ui, "projects-task-title-1", ColorToken::Label);
    ui.press("projects-complete-1");
    accent(&ui, "projects-task-title-1", ColorToken::LabelSecondary);

    let mine = ui.node("projects-toggle-mine");
    assert_eq!(ui.runtime().geometry(mine).unwrap().border, Edges::default());
    assert_eq!(ui.runtime().tree().visual(mine).background, Some(Color::TRANSPARENT));
    ui.press("projects-toggle-mine");
    let runtime = ui.runtime();
    assert_eq!(runtime.geometry(mine).unwrap().border, Edges::default());
    assert_eq!(runtime.tree().visual(mine).background, Some(runtime.tree().theme().get(ColorToken::AccentSubtle)));
}

#[test]
fn preferences_cancel_discards_the_draft_and_done_persists_it() {
    use octara_projects::model::SortOrder;

    let directory = tempfile::tempdir().unwrap();
    let store = Store::new(directory.path().join("workspace.json"));
    let mut ui = Workspace::mount(Options { store: Some(store.clone()), ..Default::default() }, octara_projects::window_options().viewport);
    let order = || store.load().unwrap().preferences.sort;

    ui.press("projects-settings");
    ui.press("projects-settings-sort-option-priority");
    assert_eq!(order(), SortOrder::Recent);
    ui.press("projects-settings-dialog-cancel");

    ui.press("projects-settings");
    ui.press("projects-settings-done");
    assert_eq!(order(), SortOrder::Recent);

    ui.press("projects-settings");
    ui.press("projects-settings-sort-option-priority");
    ui.press("projects-settings-done");
    assert_eq!(order(), SortOrder::Priority);
}

#[test]
fn native_titlebar_aligns_all_panes_and_reserves_the_traffic_lights() {
    let mut ui = Workspace::default();
    let traffic = Rect::new(14.0, 18.0, 56.0, 14.0);
    ui.driver
        .dispatch(
            ui.window,
            Input::Host(HostReply::ChromeChanged(SurfaceChromeMetrics {
                titlebar_height: 50.0,
                traffic_light_rect: Some(traffic),
                leading_inset: traffic.right(),
                trailing_inset: 0.0,
                ..Default::default()
            })),
        )
        .unwrap();
    ui.settle();
    for id in ["projects-sidebar-titlebar", "projects-list-titlebar", "projects-detail-titlebar"] {
        let rect = ui.rect(id);
        assert!((rect.y + rect.h / 2.0 - 25.0).abs() < 0.05, "{id}: {rect:?}");
        assert_eq!(rect.h, 50.0);
    }
    let search = ui.rect("projects-show-search");
    let filters = ui.rect("projects-filters");
    assert!(search.x > filters.right() && search.right() < ui.rect("projects-list-titlebar").right());

    ui.press("projects-toggle-sidebar");
    assert!(!ui.shown("projects-sidebar"));
    assert!(ui.rect("projects-toggle-sidebar").x > traffic.right());

    let platform = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CTRL };
    ui.key(Key::Char('f'), platform);
    assert!(!ui.shown("projects-sidebar"));
    assert_eq!(ui.runtime().tree().focus(), Some(ui.node("projects-search")));
}

#[test]
fn compact_find_reveals_the_task_list_from_the_inspector() {
    let mut ui = Workspace::mount(Options::default(), SurfaceViewport::new(Size::new(430.0, 860.0), 2.0));
    let search = ui.node("projects-search");
    ui.press("projects-task-1");
    assert!(ui.shown("projects-detail"));
    assert!(!ui.shown("projects-list-pane"));

    let platform = if cfg!(target_os = "macos") { Modifiers::META } else { Modifiers::CTRL };
    ui.key(Key::Char('f'), platform);
    assert!(ui.shown("projects-list-pane"));
    assert!(!ui.shown("projects-sidebar") && !ui.shown("projects-detail"));
    assert_eq!(ui.node("projects-search"), search);
    assert_eq!(ui.runtime().tree().focus(), Some(search));
}

#[test]
fn structured_sidebar_preserves_navigation_and_disclosure() {
    let mut ui = Workspace::default();
    ui.press("projects-navigation-row-workspace-disclosure");
    assert!(!ui.shown("projects-navigation-row-web"));
    ui.press("projects-navigation-row-workspace-disclosure");
    ui.press("projects-navigation-row-web");
    assert_eq!(ui.text("projects-collection-title"), "Web");
    ui.press("projects-navigation-row-all");
    assert_eq!(ui.text("projects-result-count"), "1200 tasks");

    let mut compact = Workspace::mount(Options::default(), SurfaceViewport::new(Size::new(430.0, 860.0), 2.0));
    compact.press("projects-toggle-sidebar");
    compact.press("projects-navigation-row-all");
    assert!(compact.shown("projects-list-pane"));
    assert!(!compact.shown("projects-sidebar"));
}

#[test]
fn task_rows_use_desktop_and_touch_heights_without_replacing_the_row() {
    use octara::model::interaction::input::{PointerId, PointerKind};

    let mut ui = Workspace::default();
    let row = ui.node("projects-task-1");
    let rect = ui.rect("projects-task-1");
    assert_eq!(rect.h, 34.0);
    let pos = Point::new(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
    let target = ui.runtime().hit_test(pos).expect("the task row accepts pointer input");
    let id = PointerId(1);
    ui.driver
        .dispatch(
            ui.window,
            Input::Interaction(InteractionEvent::PointerDown {
                id,
                kind: PointerKind::Touch,
                target,
                pos,
                button: Button::Primary,
                mods: Modifiers::empty(),
            }),
        )
        .unwrap();
    ui.driver.dispatch(ui.window, Input::Interaction(InteractionEvent::PointerCancel { id })).unwrap();
    ui.settle();
    assert_eq!(ui.node("projects-task-1"), row);
    assert_eq!(ui.rect("projects-task-1").h, 44.0);

    ui.viewport(SurfaceViewport::new(Size::new(260.0, 720.0), 2.0));
    let titlebar = ui.rect("projects-list-titlebar");
    for id in ["projects-toggle-sidebar", "projects-new-task-compact", "projects-sync", "projects-filters", "projects-show-search"] {
        let button = ui.rect(id);
        assert!(button.h >= 44.0 - 0.05, "{id}: {button:?}");
        assert!(titlebar.intersect(&button).w >= button.w - 0.05, "{id}: {button:?}, titlebar: {titlebar:?}");
    }
}
