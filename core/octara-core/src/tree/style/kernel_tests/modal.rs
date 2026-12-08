use super::*;
use crate::model::scene::style::Display;
use crate::tree::overlay::{LayerGroupId, LayerPolicy};
use crate::tree::transaction::OverlaySpec;

static INACTIVE: CompiledStyle = CompiledStyle::new(
    [0; 3],
    &[],
    &[],
    &[],
    &[
        (StyleCondition::InactiveWindow, &[StyleProp::Opacity(0.75)]),
        (StyleCondition::InactiveState(State::CHECKED), &[StyleProp::Opacity(0.5)]),
        (StyleCondition::InactiveState(State::FOCUSED), &[StyleProp::Opacity(0.25)]),
    ],
);

fn inactive_style() -> NodeChange {
    NodeChange::Style(Box::new(AuthoredStyle { compiled: Some(&INACTIVE), ..Default::default() }))
}

#[test]
fn modal_activity_isolates_cached_styles_and_preserves_portal_focus_through_exit() {
    let mut tree = Tree::new(TreeId::new([63, 92], 7), Theme::default());
    let root = tree.node_ref(tree.root());
    let overlays = tree.node_ref(tree.overlay_root());
    let mut tx = tree.transaction();
    let opener = tx.create(NodeSpec::new(NodeContent::Box));
    let lower = tx.create(NodeSpec::new(NodeContent::Box));
    let popup = tx.create(NodeSpec::new(NodeContent::Box));
    for node in [opener, lower, popup] {
        tx.change(node, inactive_style());
        tx.change(node, NodeChange::Flags(NodeFlags::FOCUSABLE | NodeFlags::AUTOFOCUS));
    }
    tx.place(root, 0, opener);
    tx.place(overlays, 0, lower);
    tx.place(overlays, 1, popup);
    tx.change(lower, NodeChange::Overlay(OverlaySpec { mount: Some((opener.into(), 0)), ..Default::default() }));
    let (receipt, _) = tree.apply(tx.finish()).unwrap();
    let [opener, lower, popup] = [opener, lower, popup].map(|node| receipt.node(node).unwrap());
    let opacity = |tree: &Tree, nodes: [crate::tree::NodeId; 3]| nodes.map(|node| tree.visual(node).opacity);
    let focus = |tree: &mut Tree, node| tree.apply_runtime(RuntimeOp::SetFocus { node: Some(node), visible: true });
    focus(&mut tree, opener);
    assert_eq!(tree.style_ids(opener), tree.style_ids(lower));
    assert_eq!(opacity(&tree, [opener, lower, popup]), [1.0; 3]);

    let mut tx = tree.transaction();
    tx.change(
        tree.node_ref(lower),
        NodeChange::Overlay(OverlaySpec {
            layer: Some(LayerPolicy::modal()),
            mount: Some((tree.node_ref(opener), 0)),
            ..Default::default()
        }),
    );
    let (_, delta) = tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.focus(), Some(lower));
    assert_eq!(opacity(&tree, [opener, lower, popup]), [0.75, 1.0, 0.75]);
    assert_eq!(tree.style_ids(opener), tree.style_ids(popup));
    assert!(delta.paint_dirty.contains(&opener));
    assert!(!delta.paint_dirty.contains(&lower));
    assert!(delta.layout_dirty.is_empty());

    let mut tx = tree.transaction();
    tx.change(
        tree.node_ref(popup),
        NodeChange::Overlay(OverlaySpec {
            layer: Some(LayerPolicy::non_modal()),
            mount: Some((tree.node_ref(lower), 1)),
            ..Default::default()
        }),
    );
    let (_, delta) = tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.focus(), Some(lower));
    assert!(delta.paint_dirty.contains(&popup));
    assert_eq!(opacity(&tree, [opener, lower, popup]), [0.75, 1.0, 1.0]);
    tree.apply_runtime(RuntimeOp::SetState { node: opener, state: State::CHECKED, on: true });
    assert_eq!(tree.visual(opener).opacity, 0.5);

    let mut tx = tree.transaction();
    let upper = tx.create(NodeSpec::new(NodeContent::Box));
    tx.change(upper, inactive_style());
    tx.change(upper, NodeChange::Flags(NodeFlags::FOCUSABLE | NodeFlags::AUTOFOCUS));
    tx.change(
        upper,
        NodeChange::Overlay(OverlaySpec {
            layer: Some(LayerPolicy::modal()),
            mount: Some((tree.node_ref(lower), 2)),
            ..Default::default()
        }),
    );
    tx.place(overlays, 2, upper);
    let (receipt, _) = tree.apply(tx.finish()).unwrap();
    let upper = receipt.node(upper).unwrap();
    assert_eq!(tree.focus(), Some(upper));
    assert_eq!(opacity(&tree, [lower, popup, upper]), [0.75, 0.75, 1.0]);

    tree.apply_runtime(RuntimeOp::SetWindowActive(false));
    assert_eq!(opacity(&tree, [lower, popup, upper]), [0.75, 0.75, 0.25]);
    let mut tx = tree.transaction();
    tx.retire(tree.node_ref(upper), Retirement::Exit);
    tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.focus(), Some(lower));
    assert_eq!(tree.visual(lower).opacity, 0.25);
    tree.apply_runtime(RuntimeOp::SetWindowActive(true));
    assert_eq!(opacity(&tree, [opener, lower, popup]), [0.5, 1.0, 1.0]);
    let delta = tree.apply_runtime(RuntimeOp::FinishExit(tree.pending_exit(upper).unwrap()));
    assert!(!delta.paint_dirty.contains(&opener));
    assert!(!delta.paint_dirty.contains(&lower));

    let mut tx = tree.transaction();
    tx.retire(tree.node_ref(lower), Retirement::Exit);
    tree.apply(tx.finish()).unwrap();
    assert!(tree.pending_exit(lower).is_some());
    assert_eq!(tree.front_modal(), None);
    assert_eq!(tree.visual(opener).opacity, 1.0);
    assert_eq!(tree.focus(), Some(opener));
}

#[test]
fn modal_styles_follow_visibility_paint_order_and_group_changes() {
    let mut tree = Tree::new(TreeId::new([63, 92], 8), Theme::default());
    let root = tree.node_ref(tree.root());
    let group = LayerGroupId::new();
    let mut tx = tree.transaction();
    let [lower, upper, background] = [0, 1, 2].map(|index| {
        let node = tx.create(NodeSpec::new(NodeContent::Box));
        tx.place(root, index, node);
        node
    });
    tx.change(lower, NodeChange::Overlay(OverlaySpec { layer: Some(LayerPolicy::modal()), ..Default::default() }));
    tx.change(
        upper,
        NodeChange::Overlay(OverlaySpec { layer: Some(LayerPolicy { group: Some(group), ..LayerPolicy::modal() }), ..Default::default() }),
    );
    tx.change(upper, authored(&[], &[(StyleCondition::State(State::CHECKED), vec![StyleProp::Display(Display::None)])], None));
    let unrelated = tx.create(NodeSpec::new(NodeContent::Box));
    tx.place(root, 3, unrelated);
    for index in 0..32 {
        let child = tx.create(NodeSpec::new(NodeContent::Box));
        tx.place(unrelated, index, child);
    }
    let (receipt, _) = tree.apply(tx.finish()).unwrap();
    let [lower, upper, background] = [lower, upper, background].map(|node| receipt.node(node).unwrap());
    assert_eq!(tree.front_modal(), Some(upper));
    assert_eq!(tree.style_modal, None);

    let mut tx = tree.transaction();
    tx.change(tree.node_ref(background), inactive_style());
    let (_, delta) = tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.visual(background).opacity, 0.75);
    assert!(delta.layout_dirty.is_empty());

    let mut tx = tree.transaction();
    tx.change(tree.node_ref(background), NodeChange::Overlay(OverlaySpec { group: Some(group), ..Default::default() }));
    tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.visual(background).opacity, 1.0);
    tree.style_visits = 0;
    tree.style_prunes = 0;
    tree.apply_runtime(RuntimeOp::SetState { node: upper, state: State::CHECKED, on: true });
    assert_eq!(tree.front_modal(), Some(lower));
    assert_eq!(tree.visual(background).opacity, 0.75);
    assert!(tree.style_visits < 8 && tree.style_prunes > 0);
    tree.apply_runtime(RuntimeOp::SetState { node: upper, state: State::CHECKED, on: false });
    assert_eq!(tree.visual(background).opacity, 1.0);

    let mut tx = tree.transaction();
    tx.change(tree.node_ref(lower), authored(&[StyleProp::ZIndex(1)], &[], None));
    tree.apply(tx.finish()).unwrap();
    assert_eq!(tree.front_modal(), Some(lower));
    assert_eq!(tree.visual(background).opacity, 0.75);
}
