use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::parse::Parse;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, LitBool, LitStr, Path, Type, parse_quote, parse_quote_spanned};

#[derive(Default)]
struct Options {
    module: Option<LitStr>,
    method: Option<LitStr>,
    output: Option<Type>,
    anchor: Option<LitStr>,
    execution: Option<LitStr>,
    cached: Option<LitBool>,
    sensitive: Option<LitBool>,
    api: Option<Path>,
}

impl Options {
    fn parse(input: &DeriveInput) -> syn::Result<Self> {
        let mut options = Self::default();
        for attr in input.attrs.iter().filter(|attr| attr.path().is_ident("octara_effect")) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("module") {
                    set_once(&mut options.module, meta)
                } else if meta.path.is_ident("method") {
                    set_once(&mut options.method, meta)
                } else if meta.path.is_ident("output") {
                    set_once(&mut options.output, meta)
                } else if meta.path.is_ident("anchor") {
                    set_once(&mut options.anchor, meta)
                } else if meta.path.is_ident("execution") {
                    set_once(&mut options.execution, meta)
                } else if meta.path.is_ident("cached") {
                    set_once(&mut options.cached, meta)
                } else if meta.path.is_ident("sensitive") {
                    set_once(&mut options.sensitive, meta)
                } else if meta.path.is_ident("crate") {
                    set_once(&mut options.api, meta)
                } else {
                    Err(meta.error("unknown `octara_effect` option"))
                }
            })?;
        }
        Ok(options)
    }
}

fn set_once<T: Parse>(target: &mut Option<T>, meta: ParseNestedMeta<'_>) -> syn::Result<()> {
    if target.is_some() {
        return Err(meta.error(format!("duplicate `{}` option", meta.path.get_ident().expect("known option"))));
    }
    *target = Some(meta.value()?.parse()?);
    Ok(())
}

pub(super) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(name, "`HostEffect` requires a request struct"));
    };
    let options = Options::parse(input)?;
    let missing = |option| syn::Error::new_spanned(name, format!("`HostEffect` requires an `octara_effect` `{option}` option"));
    let module = options.module.ok_or_else(|| missing("module"))?;
    let method = options.method.ok_or_else(|| missing("method"))?;
    let output = options.output.ok_or_else(|| missing("output"))?;
    for (label, value) in [("module", &module), ("method", &method)] {
        if value.value().trim().is_empty() {
            return Err(syn::Error::new_spanned(value, format!("`octara_effect` `{label}` must not be empty")));
        }
    }

    let api = options.api.unwrap_or_else(|| parse_quote!(::octara::module));
    let mut generics = input.generics.clone();
    let predicates = &mut generics.make_where_clause().predicates;
    predicates.push(parse_quote!(Self: 'static));
    predicates.push(parse_quote_spanned! {output.span()=> #output: 'static });
    let execution = match options.execution.as_ref().map(LitStr::value).as_deref() {
        None | Some("main") => quote!(#api::HostEffectExecution::Main),
        Some("worker_pool") => {
            predicates.push(parse_quote_spanned! {name.span()=> Self: ::core::marker::Send });
            predicates.push(parse_quote_spanned! {output.span()=> #output: ::core::marker::Send });
            quote!(#api::HostEffectExecution::WorkerPool)
        }
        _ => return Err(syn::Error::new_spanned(options.execution, "expected `execution = \"main\"` or `execution = \"worker_pool\"`")),
    };
    let cache = options.cached.filter(|value| value.value()).map(|_| {
        predicates.push(parse_quote_spanned! {output.span()=> #output: ::core::clone::Clone });
        quote! {
            const CACHE_OUTPUT: ::core::option::Option<#api::CloneHostEffectOutput<Self::Output>> =
                ::core::option::Option::Some(<#output as ::core::clone::Clone>::clone);
        }
    });
    let sensitive = options.sensitive.is_some_and(|value| value.value());
    let anchor = anchor_method(&data.fields, options.anchor.as_ref(), &api)?;
    let (impl_generics, type_generics, constraints) = generics.split_for_impl();
    Ok(quote! {
        impl #impl_generics #api::ModuleCall for #name #type_generics #constraints {
            const MODULE: #api::ModuleId = #api::ModuleId(#module);
            const METHOD: &'static ::core::primitive::str = #method;
            const EXECUTION: #api::HostEffectExecution = #execution;
            const SENSITIVE: ::core::primitive::bool = #sensitive;
            type Output = #output;

            #cache
            #anchor
        }

        impl #impl_generics #api::HostEffectCall for #name #type_generics #constraints {}
    })
}

fn anchor_method(fields: &Fields, anchor: Option<&LitStr>, api: &Path) -> syn::Result<Option<TokenStream>> {
    let Some(anchor) = anchor else { return Ok(None) };
    let field_name = anchor.value();
    let field_name = field_name.strip_prefix("r#").unwrap_or(&field_name);
    let field = fields.iter().filter_map(|field| field.ident.as_ref()).find(|ident| ident.unraw() == field_name);
    let field = field.ok_or_else(|| syn::Error::new_spanned(anchor, format!("`HostEffect` cannot find anchor field `{field_name}`")))?;
    Ok(Some(quote_spanned! {anchor.span()=>
        fn anchor(&self) -> ::core::option::Option<#api::SurfaceAnchor> {
            ::core::convert::Into::into(self.#field)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnoses_invalid_effect_metadata() {
        let cases = [
            ("method = \"read\", output = ()", "`HostEffect` requires an `octara_effect` `module` option"),
            ("module = \"test\", output = ()", "`HostEffect` requires an `octara_effect` `method` option"),
            ("module = \"test\", method = \"read\"", "`HostEffect` requires an `octara_effect` `output` option"),
            ("module = \"\", method = \"read\", output = ()", "`octara_effect` `module` must not be empty"),
            ("module = \"test\", method = \"\", output = ()", "`octara_effect` `method` must not be empty"),
            (
                "module = \"test\", method = \"read\", output = (), execution = \"background\"",
                "expected `execution = \"main\"` or `execution = \"worker_pool\"`",
            ),
            ("module = \"test\", method = \"read\", output = (), anchor = \"missing\"", "`HostEffect` cannot find anchor field `missing`"),
            ("module = \"test\", module = \"other\"", "duplicate `module` option"),
            ("work = true", "unknown `octara_effect` option"),
        ];
        for (options, expected) in cases {
            let input = syn::parse_str(&format!("#[octara_effect({options})] struct Request {{ anchor: SurfaceAnchor }}")).unwrap();
            assert_eq!(expand(&input).unwrap_err().to_string(), expected, "{options}");
        }
    }

    #[test]
    fn diagnoses_non_struct_inputs() {
        let input = parse_quote!(
            enum Request {
                Read,
            }
        );
        assert_eq!(expand(&input).unwrap_err().to_string(), "`HostEffect` requires a request struct");
    }
}
