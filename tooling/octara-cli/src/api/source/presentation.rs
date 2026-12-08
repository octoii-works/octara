use super::*;

/// The canonical path: the shortest outside the prelude, then the first alphabetically.
pub(super) fn canonical(paths: &BTreeSet<String>) -> (String, Vec<String>) {
    let best = paths
        .iter()
        .min_by_key(|p| (p.contains("::prelude::"), p.matches("::").count(), (*p).clone()))
        .cloned()
        .expect("at least one path");
    let aliases = paths.iter().filter(|p| **p != best).cloned().collect();
    (best, aliases)
}

/// `use` trees flattened: (the name brought in, the path it names, whether a glob).
pub(super) fn use_paths(tree: &syn::UseTree, prefix: Vec<String>) -> Vec<(String, Vec<String>, bool)> {
    let mut out = Vec::new();
    match tree {
        syn::UseTree::Path(p) => {
            let mut next = prefix;
            next.push(p.ident.to_string());
            out.extend(use_paths(&p.tree, next));
        }
        syn::UseTree::Name(n) => {
            let name = n.ident.to_string();
            let mut path = prefix.clone();
            if name == "self" {
                let last = prefix.last().cloned().unwrap_or_default();
                out.push((last, prefix, false));
            } else {
                path.push(name.clone());
                out.push((name, path, false));
            }
        }
        syn::UseTree::Rename(r) => {
            let mut path = prefix;
            path.push(r.ident.to_string());
            out.push((r.rename.to_string(), path, false));
        }
        syn::UseTree::Glob(_) => out.push((String::new(), prefix, true)),
        syn::UseTree::Group(g) => {
            for t in &g.items {
                out.extend(use_paths(t, prefix.clone()));
            }
        }
    }
    out
}

/// A type written as a path (`Signal<T>` → `Signal`), as segments.
pub(super) fn type_path(ty: &syn::Type) -> Option<Vec<String>> {
    match ty {
        syn::Type::Path(p) if p.qself.is_none() => Some(p.path.segments.iter().map(|s| s.ident.to_string()).collect()),
        syn::Type::Group(g) => type_path(&g.elem),
        syn::Type::Paren(p) => type_path(&p.elem),
        _ => None,
    }
}

pub(super) fn derives(item: &syn::Item) -> BTreeSet<String> {
    let attrs = match item {
        syn::Item::Struct(s) => &s.attrs,
        syn::Item::Enum(e) => &e.attrs,
        syn::Item::Union(u) => &u.attrs,
        _ => return BTreeSet::new(),
    };
    let mut out = BTreeSet::new();
    for a in attrs.iter().filter(|a| a.path().is_ident("derive")) {
        let _ = a.parse_nested_meta(|m| {
            if let Some(last) = m.path.segments.last() {
                out.insert(last.ident.to_string());
            }
            Ok(())
        });
    }
    out
}

/// Renders signatures with `prettyplease`, on one line.
pub(super) struct Render<'a> {
    pub(super) canon: &'a BTreeMap<Target, (String, Vec<String>)>,
    pub(super) crate_: &'a Crate,
}

fn one_line(s: &str) -> String {
    let mut out = String::new();
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out = out.replace("( ", "(").replace(", )", ")").replace(" )", ")").replace("< ", "<").replace(", >", ">").replace(", {}", " {}");
    out.strip_suffix(',').map(str::to_owned).unwrap_or(out)
}

/// Writes paths in types by their last segment (`crate::platform::Platform` → `Platform`) and
/// drops binding modifiers (`mut check`), as rustdoc shows signatures.
struct Shorten;

impl syn::visit_mut::VisitMut for Shorten {
    fn visit_path_mut(&mut self, p: &mut syn::Path) {
        if p.segments.len() > 1 {
            let last = p.segments.last().cloned().expect("a segment");
            p.segments.clear();
            p.leading_colon = None;
            p.segments.push(last);
        }
        syn::visit_mut::visit_path_mut(self, p);
    }
    fn visit_type_path_mut(&mut self, t: &mut syn::TypePath) {
        // `<T as Trait>::Output` keeps its shape.
        if t.qself.is_none() {
            self.visit_path_mut(&mut t.path);
        }
    }
    fn visit_pat_ident_mut(&mut self, p: &mut syn::PatIdent) {
        p.mutability = None;
        p.by_ref = None;
    }
    fn visit_receiver_mut(&mut self, r: &mut syn::Receiver) {
        // `mut self` is the body's business (`&mut self` is in the kind, and stays).
        r.mutability = None;
        syn::visit_mut::visit_receiver_mut(self, r);
    }
}

fn unparse(mut item: syn::Item) -> String {
    syn::visit_mut::VisitMut::visit_item_mut(&mut Shorten, &mut item);
    one_line(&prettyplease::unparse(&syn::File { shebang: None, frontmatter: None, attrs: Vec::new(), items: vec![item] }))
}

/// An expression as written, when it is a literal worth showing (`= 1.5`), else nothing.
fn literal(e: &syn::Expr) -> Option<String> {
    match e {
        syn::Expr::Lit(l) => Some(quote::ToTokens::to_token_stream(&l.lit).to_string()),
        syn::Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => literal(&u.expr).map(|v| format!("-{v}")),
        syn::Expr::Group(g) => literal(&g.expr),
        _ => None,
    }
}

impl Render<'_> {
    pub(super) fn ty(&self, t: &syn::Type) -> String {
        let s = unparse(syn::parse_quote!(type __T = #t;));
        s.strip_prefix("type __T = ").and_then(|s| s.strip_suffix(';')).unwrap_or(&s).to_string()
    }

    pub(super) fn path_text(&self, p: &syn::Path) -> String {
        let t: syn::Type = syn::parse_quote!(#p);
        self.ty(&t)
    }

    pub(super) fn generics(&self, g: &syn::Generics) -> String {
        if g.params.is_empty() {
            return String::new();
        }
        let params = &g.params;
        let s = unparse(syn::parse_quote!(struct __S<#params>;));
        s.strip_prefix("struct __S").and_then(|s| s.strip_suffix(';')).unwrap_or("").to_string()
    }

    pub(super) fn where_clause(&self, g: &syn::Generics) -> String {
        match &g.where_clause {
            Some(w) if !w.predicates.is_empty() => {
                let s = unparse(syn::parse_quote!(struct __S #w;));
                s.strip_prefix("struct __S").and_then(|s| s.strip_suffix(';')).unwrap_or("").to_string()
            }
            _ => String::new(),
        }
    }

    fn sig(&self, vis: &syn::Visibility, sig: &syn::Signature) -> String {
        let f: syn::ItemFn = syn::parse_quote!(#vis #sig {});
        let s = unparse(syn::Item::Fn(f));
        s.strip_suffix("{}").map(str::trim_end).unwrap_or(&s).to_string()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn item(&self, path: &str, kind: Kind, sig: String, docs: &str, file: &str, line: usize, dep: Option<String>) -> Item {
        Item {
            path: path.to_string(),
            kind,
            sig,
            within: String::new(),
            docs: docs.to_string(),
            file: format!("{file}:{line}"),
            aliases: Vec::new(),
            traits: Vec::new(),
            implementors: Vec::new(),
            links: Vec::new(),
            target: String::new(),
            deprecated: dep,
        }
    }

    /// An item with its links resolved in `module` (`Self` being the type a member is of).
    pub(super) fn with_links(&self, mut it: Item, module: &[String]) -> Item {
        let parent = it.path.rsplit_once("::").map(|(p, _)| p.to_string());
        it.links = self.links(&it.docs, module, parent.as_deref());
        it
    }

    /// The public paths intra-doc links in `docs` name (`[`Signal`]`, `[text](Self::x)`).
    pub(super) fn links(&self, docs: &str, module: &[String], parent: Option<&str>) -> Vec<String> {
        let m = self.crate_.modules.iter().position(|x| x.path == module).unwrap_or(0);
        let mut out = BTreeSet::new();
        let mut rest = docs;
        while let Some(open) = rest.find('[') {
            let after = &rest[open + 1..];
            let Some(close) = after.find(']') else { break };
            let text = &after[..close];
            let tail = &after[close + 1..];
            let target = match tail.strip_prefix('(').and_then(|t| t.find(')').map(|e| &t[..e])) {
                Some(t) if !t.contains("://") && !t.contains('.') && !t.contains('#') => t,
                Some(_) => "",
                None => text.trim_matches('`'),
            };
            let target = target.trim_end_matches("()");
            let resolved_self = target.strip_prefix("Self::").and_then(|rest| parent.map(|p| format!("{p}::{rest}")));
            if let Some(p) = resolved_self {
                out.insert(p);
                rest = &after[close + 1..];
                continue;
            }
            if !target.is_empty() && target.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ':') {
                let segs: Vec<String> = target.split("::").map(str::to_owned).collect();
                // The longest prefix that resolves; the rest are members.
                for k in (1..=segs.len()).rev() {
                    let found = self.crate_.resolve(m, &segs[..k], 0).into_iter().find_map(|t| self.canon.get(&t).map(|c| c.0.clone()));
                    if let Some(p) = found {
                        out.insert(std::iter::once(p).chain(segs[k..].iter().cloned()).collect::<Vec<_>>().join("::"));
                        break;
                    }
                }
            }
            rest = &after[close + 1..];
        }
        out.into_iter().collect()
    }

    /// A definition's entry and its own members (fields, variants, trait items).
    pub(super) fn def(&self, item: &syn::Item, path: &str, module: &Module) -> Option<(Item, Vec<Item>)> {
        let file = &module.file;
        let mut own = Vec::new();
        let (kind, sig, attrs, line) = match item {
            syn::Item::Fn(f) => (Kind::Fn, self.sig(&f.vis, &f.sig), &f.attrs, self::line(f.sig.ident.span())),
            syn::Item::Struct(s) => {
                let mut c = s.clone();
                c.attrs.clear();
                let named = matches!(s.fields, syn::Fields::Named(_));
                let has = !s.fields.is_empty();
                if let syn::Fields::Named(f) = &mut c.fields {
                    f.named.clear();
                }
                if let syn::Fields::Unnamed(f) = &mut c.fields {
                    for field in f.unnamed.iter_mut() {
                        field.attrs.clear();
                        if !is_pub(&field.vis) {
                            field.ty = syn::parse_quote!(_);
                            field.vis = syn::Visibility::Inherited;
                        }
                    }
                }
                let mut sig = unparse(syn::Item::Struct(c));
                if named {
                    sig = sig.replace(" {}", if has { " { .. }" } else { " {}" });
                }
                if let syn::Fields::Named(f) = &s.fields {
                    for field in &f.named {
                        if !is_pub(&field.vis) || hidden(&field.attrs) {
                            continue;
                        }
                        let name = field.ident.as_ref().expect("named").to_string();
                        own.push(self.with_links(
                            self.item(
                                &format!("{path}::{name}"),
                                Kind::Field,
                                format!("pub {name}: {}", self.ty(&field.ty)),
                                &docs(&field.attrs),
                                file,
                                self::line(field.span()),
                                deprecated(&field.attrs),
                            ),
                            &module.path,
                        ));
                    }
                }
                (Kind::Struct, sig, &s.attrs, self::line(s.ident.span()))
            }
            syn::Item::Union(u) => {
                (Kind::Union, format!("pub union {}{}", u.ident, self.generics(&u.generics)), &u.attrs, self::line(u.ident.span()))
            }
            syn::Item::Enum(e) => {
                for v in &e.variants {
                    if hidden(&v.attrs) {
                        continue;
                    }
                    let name = v.ident.to_string();
                    let sig = match &v.fields {
                        syn::Fields::Unit => match &v.discriminant {
                            Some((_, d)) => format!("{name} = {}", quote::ToTokens::to_token_stream(d)),
                            None => name.clone(),
                        },
                        syn::Fields::Unnamed(f) => {
                            format!("{name}({})", f.unnamed.iter().map(|x| self.ty(&x.ty)).collect::<Vec<_>>().join(", "))
                        }
                        syn::Fields::Named(f) => format!(
                            "{name} {{ {} }}",
                            f.named
                                .iter()
                                .map(|x| format!("{}: {}", x.ident.as_ref().expect("named"), self.ty(&x.ty)))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    };
                    own.push(self.with_links(
                        self.item(
                            &format!("{path}::{name}"),
                            Kind::Variant,
                            sig,
                            &docs(&v.attrs),
                            file,
                            self::line(v.ident.span()),
                            deprecated(&v.attrs),
                        ),
                        &module.path,
                    ));
                }
                let vis = if is_pub(&e.vis) { "pub " } else { "" };
                (
                    Kind::Enum,
                    format!("{vis}enum {}{}{}", e.ident, self.generics(&e.generics), self.where_clause(&e.generics)),
                    &e.attrs,
                    self::line(e.ident.span()),
                )
            }
            syn::Item::Trait(t) => {
                let mut c = t.clone();
                c.attrs.clear();
                c.items.clear();
                let sig = unparse(syn::Item::Trait(c));
                let sig = sig.strip_suffix("{}").map(str::trim_end).unwrap_or(&sig).to_string();
                for ti in &t.items {
                    if let Some(member) = self.trait_item(ti, path, &module.path) {
                        own.push(member);
                    }
                }
                (Kind::Trait, sig, &t.attrs, self::line(t.ident.span()))
            }
            syn::Item::Const(c) => {
                (Kind::Const, format!("pub const {}: {}", c.ident, self.ty(&c.ty)), &c.attrs, self::line(c.ident.span()))
            }
            syn::Item::Static(s) => {
                let m = if matches!(s.mutability, syn::StaticMutability::Mut(_)) { "mut " } else { "" };
                (Kind::Static, format!("pub static {m}{}: {}", s.ident, self.ty(&s.ty)), &s.attrs, self::line(s.ident.span()))
            }
            syn::Item::Type(t) => (
                Kind::TypeAlias,
                format!("pub type {}{} = {}", t.ident, self.generics(&t.generics), self.ty(&t.ty)),
                &t.attrs,
                self::line(t.ident.span()),
            ),
            syn::Item::Macro(m) => {
                let name = m.ident.as_ref()?.to_string();
                (Kind::Macro, format!("macro_rules! {name}"), &m.attrs, self::line(m.ident.as_ref()?.span()))
            }
            _ => return None,
        };
        // A proc macro crate's attribute and function-like macros.
        let kind = if matches!(item, syn::Item::Fn(_))
            && ["proc_macro", "proc_macro_attribute", "proc_macro_derive"].iter().any(|a| has_attr(attrs, a))
        {
            Kind::Macro
        } else {
            kind
        };
        let entry = self.with_links(self.item(path, kind, sig, &docs(attrs), file, line, deprecated(attrs)), &module.path);
        Some((entry, own))
    }

    fn trait_item(&self, ti: &syn::TraitItem, parent: &str, module: &[String]) -> Option<Item> {
        let file = &self.crate_.modules.iter().find(|m| m.path == module).map(|m| m.file.clone()).unwrap_or_default();
        let it = match ti {
            syn::TraitItem::Fn(f) => {
                if hidden(&f.attrs) {
                    return None;
                }
                let kind = if f.sig.receiver().is_some() { Kind::Method } else { Kind::AssocFn };
                self.item(
                    &format!("{parent}::{}", f.sig.ident),
                    kind,
                    self.sig(&syn::Visibility::Inherited, &f.sig),
                    &docs(&f.attrs),
                    file,
                    line(f.sig.ident.span()),
                    deprecated(&f.attrs),
                )
            }
            syn::TraitItem::Const(c) => self.item(
                &format!("{parent}::{}", c.ident),
                Kind::AssocConst,
                format!("const {}: {}", c.ident, self.ty(&c.ty)),
                &docs(&c.attrs),
                file,
                line(c.ident.span()),
                None,
            ),
            syn::TraitItem::Type(t) => self.item(
                &format!("{parent}::{}", t.ident),
                Kind::AssocType,
                format!("type {}", t.ident),
                &docs(&t.attrs),
                file,
                line(t.ident.span()),
                None,
            ),
            _ => return None,
        };
        Some(self.with_links(it, module))
    }

    pub(super) fn impl_item(&self, ii: &syn::ImplItem, parent: &str, module: &[String]) -> Option<Item> {
        let file = &self.crate_.modules.iter().find(|m| m.path == module).map(|m| m.file.clone()).unwrap_or_default();
        let it = match ii {
            syn::ImplItem::Fn(f) => {
                if !is_pub(&f.vis) || hidden(&f.attrs) || test_only(&f.attrs) {
                    return None;
                }
                let kind = if f.sig.receiver().is_some() { Kind::Method } else { Kind::AssocFn };
                self.item(
                    &format!("{parent}::{}", f.sig.ident),
                    kind,
                    self.sig(&f.vis, &f.sig),
                    &docs(&f.attrs),
                    file,
                    line(f.sig.ident.span()),
                    deprecated(&f.attrs),
                )
            }
            syn::ImplItem::Const(c) => {
                if !is_pub(&c.vis) || hidden(&c.attrs) {
                    return None;
                }
                let v = literal(&c.expr).map(|v| format!(" = {v}")).unwrap_or_default();
                self.item(
                    &format!("{parent}::{}", c.ident),
                    Kind::AssocConst,
                    format!("pub const {}: {}{v}", c.ident, self.ty(&c.ty)),
                    &docs(&c.attrs),
                    file,
                    line(c.ident.span()),
                    deprecated(&c.attrs),
                )
            }
            _ => return None,
        };
        Some(self.with_links(it, module))
    }
}
