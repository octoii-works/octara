//! Projects retained semantics and geometry into an owned UI Automation tree.

use octara::{HostEngine, runtime::SurfaceRuntime};
use octara_core::model::{
    interaction::semantic::{ScrollTarget, SemanticRole, SemanticSnapshot},
    interaction::state::{Checked, NumericRange},
    scene::geometry::{Point, Rect, Vec2},
    scene::identity::{NodeId, TargetGuard},
};
use octara_pipeline::SceneProjector;
use std::{collections::HashMap, sync::Arc};
use windows::Win32::UI::Accessibility::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Element {
    Root,
    Node(TargetGuard),
}

pub(super) struct Node {
    pub parent: Option<Element>,
    pub children: Vec<Element>,
    pub bounds: Option<Rect>,
    pub role: SemanticRole,
    pub control: UIA_CONTROLTYPE_ID,
    pub name: String,
    pub automation_id: Option<String>,
    pub help: Option<String>,
    pub value: Option<String>,
    pub enabled: bool,
    pub focusable: bool,
    pub password: bool,
    pub invoke: bool,
    pub editable: bool,
    pub range: Option<NumericRange>,
    pub set_range: bool,
    pub checked: Option<Checked>,
    pub expanded: Option<bool>,
    pub selected: Option<bool>,
    pub selection: Option<Element>,
    pub selection_group: bool,
    pub multiple: bool,
    pub scroll_to: Option<(TargetGuard, ScrollTarget)>,
}

impl Node {
    pub fn root(name: String) -> Self {
        Self::new(SemanticRole::Window, UIA_PaneControlTypeId, name)
    }

    fn new(role: SemanticRole, control: UIA_CONTROLTYPE_ID, name: String) -> Self {
        Self {
            parent: None,
            children: Vec::new(),
            bounds: None,
            role,
            control,
            name,
            automation_id: None,
            help: None,
            value: None,
            enabled: true,
            focusable: false,
            password: false,
            invoke: false,
            editable: false,
            range: None,
            set_range: false,
            checked: None,
            expanded: None,
            selected: None,
            selection: None,
            selection_group: false,
            multiple: false,
            scroll_to: None,
        }
    }
}

pub(super) struct Snapshot {
    pub nodes: HashMap<Element, Arc<Node>>,
    pub focus: Option<Element>,
    order: Vec<Element>,
}

impl Snapshot {
    pub fn empty(name: String) -> Self {
        Self { nodes: HashMap::from([(Element::Root, Arc::new(Node::root(name)))]), focus: None, order: Vec::new() }
    }

    pub fn same_structure(&self, other: &Self) -> bool {
        self.nodes.len() == other.nodes.len()
            && self.nodes.iter().all(|(id, node)| other.nodes.get(id).is_some_and(|old| old.children == node.children))
    }

    pub fn members(&self, group: Element) -> Vec<Element> {
        self.order.iter().copied().filter(|id| self.nodes[id].selection == Some(group)).collect()
    }

    pub fn hit(&self, point: Point) -> Element {
        self.order.iter().rev().copied().find(|id| self.nodes[id].bounds.is_some_and(|rect| rect.contains(point))).unwrap_or(Element::Root)
    }
}

pub(super) fn project(runtime: &SurfaceRuntime, snapshot: SemanticSnapshot, name: String) -> Snapshot {
    let tree = runtime.tree();
    let root = tree.root();
    let mut nodes = HashMap::from([(Element::Root, Node::root(name))]);
    let mut order = Vec::with_capacity(snapshot.nodes.len());
    let key = |target: TargetGuard| if target.node() == Some(root) { Element::Root } else { Element::Node(target) };
    let engine = runtime.host_engine::<SceneProjector>();
    let viewport = runtime.options().viewport.visible_bounds();

    for item in snapshot.nodes {
        let Some(id) = item.target.node().filter(|&id| id != root) else { continue };
        let parent = item.parent.map_or(Element::Root, key);
        let Some(parent_node) = nodes.get(&parent) else { continue };
        let id_key = key(item.target);
        let semantic = tree.semantics(id);
        let password = item.sensitive && item.role == SemanticRole::Input;
        let mut name = if item.sensitive {
            if password { "Password".into() } else { String::new() }
        } else {
            item.label.or_else(|| item.text.clone().filter(|_| item.role != SemanticRole::Input)).unwrap_or_default()
        };
        if name.is_empty() && !item.sensitive && tree.has_activation_handler(id) {
            name = tree
                .subtree(id)
                .filter(|&child| {
                    tree.is_accessible_without_modal(child)
                        && !tree.is_semantically_decorative(child)
                        && !tree.is_semantically_sensitive(child)
                })
                .find_map(|child| tree.text(child).map(|slot| slot.text.to_string()))
                .unwrap_or_default();
        }
        let mut node = Node::new(item.role, control_type(item.role, parent_node.role), name);
        node.parent = Some(parent);
        node.enabled = tree.is_interactive(id) && !tree.is_busy(id);
        node.focusable = tree.is_focusable(id);
        node.password = password;
        node.invoke = !item.sensitive && (tree.has_activation_handler(id) || tree.link(id).is_some());
        node.editable = !item.sensitive && item.role == SemanticRole::Input && tree.editor(id).is_some();

        if !item.sensitive {
            node.automation_id = tree.provenance(id).and_then(|slot| slot.id.as_ref().or(slot.test_id.as_ref())).map(ToString::to_string);
            node.help = semantic.and_then(|slot| slot.description.as_deref()).map(str::to_owned);
            node.value = if node.editable {
                Some(item.text.unwrap_or_default())
            } else {
                semantic.and_then(|slot| slot.value.as_deref()).map(str::to_owned)
            };
            node.range = semantic.and_then(|slot| slot.numeric_range).filter(|range| {
                range.min.is_finite() && range.max.is_finite() && range.min <= range.max && range.value.is_some_and(f64::is_finite)
            });
            node.set_range = item.actions.iter().any(|action| action.name == "set_value");
            node.checked = semantic.and_then(|slot| slot.checked);
            node.expanded = semantic.and_then(|slot| slot.expanded);
            node.selected = semantic.and_then(|slot| slot.selected);
            node.multiple = semantic.and_then(|slot| slot.multiselectable).unwrap_or(false);
        }

        // Kit radios in a Select are checkable toggles without a checkbox or switch flag.
        let flags = tree.node(id).map(|node| node.flags).unwrap_or_default();
        if item.role == SemanticRole::Toggle
            && parent_node.role == SemanticRole::Select
            && !flags.intersects(octara::tree::NodeFlags::CHECKBOX_STYLE | octara::tree::NodeFlags::SWITCH_STYLE)
        {
            node.control = UIA_RadioButtonControlTypeId;
            node.selected = node.checked.map(|value| value == Checked::Checked);
            node.checked = None;
        }
        if !item.sensitive && node.selected.is_some() {
            node.selection = std::iter::successors(Some(parent), |parent| nodes.get(parent)?.parent).find(|parent| {
                nodes.get(parent).is_some_and(|node| {
                    matches!(node.role, SemanticRole::Select | SemanticRole::TabList | SemanticRole::List | SemanticRole::Tree)
                })
            });
        }

        let bounds = engine.and_then(|engine| engine.interaction_bounds(tree, id)).or_else(|| tree.node_bounds(id));
        node.bounds = bounds
            .map(|bounds| bounds.intersect(&tree.node_clip(id).unwrap_or(viewport)))
            .filter(|bounds| !bounds.is_empty() && [bounds.x, bounds.y, bounds.w, bounds.h].into_iter().all(f32::is_finite));
        if node.range.is_some() && node.role == SemanticRole::Input {
            node.control = UIA_SliderControlTypeId;
        }
        node.scroll_to = bounds.and_then(|bounds| scroll_to(tree, id, bounds));
        if node.invoke
            && let Some(selection) = node.selection
            && let Some(group) = nodes.get_mut(&selection)
        {
            group.selection_group = true;
        }
        nodes.get_mut(&parent).expect("projected parent").children.push(id_key);
        nodes.insert(id_key, node);
        order.push(id_key);
    }

    let focus = tree.focus().map(|node| key(tree.guard(node))).filter(|focus| nodes.contains_key(focus));
    Snapshot { nodes: nodes.into_iter().map(|(id, node)| (id, Arc::new(node))).collect(), focus, order }
}

fn scroll_to(tree: &octara::Tree, node: NodeId, bounds: Rect) -> Option<(TargetGuard, ScrollTarget)> {
    let mut parent = tree.logical_parent(node);
    while let Some(id) = parent {
        if let Some(scroll) = tree.scroll(id) {
            let viewport = tree.node_bounds(id)?;
            let reveal = |start: f32, end: f32, low: f32, high: f32| {
                if start < low {
                    start - low
                } else if end > high {
                    end - high
                } else {
                    0.0
                }
            };
            let offset = Vec2::new(
                (scroll.offset.x + reveal(bounds.x, bounds.right(), viewport.x, viewport.right())).max(0.0),
                (scroll.offset.y + reveal(bounds.y, bounds.bottom(), viewport.y, viewport.bottom())).max(0.0),
            );
            return Some((tree.guard(id), ScrollTarget::Offset(offset)));
        }
        parent = tree.logical_parent(id);
    }
    None
}

fn control_type(role: SemanticRole, parent: SemanticRole) -> UIA_CONTROLTYPE_ID {
    match role {
        SemanticRole::Window | SemanticRole::Dialog => UIA_WindowControlTypeId,
        SemanticRole::Button => UIA_ButtonControlTypeId,
        SemanticRole::Toggle => UIA_CheckBoxControlTypeId,
        SemanticRole::Input => UIA_EditControlTypeId,
        SemanticRole::Select => UIA_ComboBoxControlTypeId,
        SemanticRole::TabList => UIA_TabControlTypeId,
        SemanticRole::Tab => UIA_TabItemControlTypeId,
        SemanticRole::List => UIA_ListControlTypeId,
        SemanticRole::Table => UIA_TableControlTypeId,
        SemanticRole::Tree => UIA_TreeControlTypeId,
        SemanticRole::Menu => UIA_MenuControlTypeId,
        SemanticRole::Item => match parent {
            SemanticRole::Menu => UIA_MenuItemControlTypeId,
            SemanticRole::Tree => UIA_TreeItemControlTypeId,
            SemanticRole::Table => UIA_DataItemControlTypeId,
            _ => UIA_ListItemControlTypeId,
        },
        SemanticRole::Progress => UIA_ProgressBarControlTypeId,
        SemanticRole::Status => UIA_StatusBarControlTypeId,
        SemanticRole::Link => UIA_HyperlinkControlTypeId,
        SemanticRole::Heading | SemanticRole::Text => UIA_TextControlTypeId,
        SemanticRole::Code | SemanticRole::Diff | SemanticRole::Terminal => UIA_DocumentControlTypeId,
        SemanticRole::Splitter => UIA_ThumbControlTypeId,
        SemanticRole::Media => UIA_ImageControlTypeId,
        SemanticRole::Container | SemanticRole::Region => UIA_GroupControlTypeId,
    }
}
