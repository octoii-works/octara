use super::SurfaceRuntime;
use crate::model::inspect::diagnostics::{Diagnostic, codes};
use crate::tree::NodeId;
use rustc_hash::FxHashSet;

#[derive(Default)]
pub(super) struct SymbolWarnings {
    reported: FxHashSet<(NodeId, Option<String>)>,
    #[cfg(debug_assertions)]
    unresolved: FxHashSet<NodeId>,
}

impl SurfaceRuntime {
    pub(crate) fn diagnose_symbols(&mut self) {
        let tree = &self.tree;
        let scale = self.options.viewport.scale;
        let surface = self.engine.symbol_surface();
        self.symbol_warnings.reported.retain(|(node, _)| tree.is_live(*node));
        #[cfg(debug_assertions)]
        self.symbol_warnings.unresolved.clear();
        let icons = tree.standalone_icons().map(|(node, icon)| (node, icon, tree.text_style(node).font_size)).chain(tree.inline_icons());
        for (node, icon, points) in icons {
            let Some(symbol) = icon.symbol().filter(|symbol| symbol.fallback.is_none()) else { continue };
            if !tree.is_shown(node) || self.engine.has_symbol(symbol, points, scale) {
                continue;
            }
            #[cfg(debug_assertions)]
            self.symbol_warnings.unresolved.insert(node);
            let identifier = symbol.platform_identifier(surface);
            if !self.symbol_warnings.reported.insert((node, identifier.clone())) {
                continue;
            }
            let subject =
                identifier.map_or_else(|| "No symbol identifier was supplied".to_owned(), |name| format!("Symbol `{name}` is unavailable"));
            let mut path = std::iter::successors(Some(node), |&node| tree.physical_parent(node))
                .map(|node| {
                    tree.provenance(node)
                        .and_then(|origin| origin.id.as_deref().or(origin.test_id.as_deref()))
                        .map_or_else(|| format!("{node:?}"), str::to_owned)
                })
                .collect::<Vec<_>>();
            path.reverse();
            let mut diagnostic =
                Diagnostic::new(&codes::MISSING_PLATFORM_SYMBOL, format!("{subject} on {surface:?} at /{}", path.join("/")));
            diagnostic.location = tree.provenance(node).map(|origin| origin.origin.to_string());
            self.pending.diagnostics.push(diagnostic);
        }
    }

    /// Whether the node has an unresolved platform symbol for the current projection.
    #[cfg(debug_assertions)]
    pub fn devtools_missing_symbol(&self, node: NodeId) -> bool {
        self.symbol_warnings.unresolved.contains(&node)
    }
}
