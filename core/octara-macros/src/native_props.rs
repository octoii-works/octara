use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::{Data, DataStruct, DeriveInput, Fields, GenericParam, Generics, Ident, Path, parse_quote, parse_quote_spanned};

pub(super) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let name = &input.ident;
    let visibility = &input.vis;
    let fields = match &input.data {
        Data::Struct(DataStruct { fields: Fields::Named(fields), .. }) => fields.named.iter().collect::<Vec<_>>(),
        Data::Struct(DataStruct { fields: Fields::Unit, .. }) => Vec::new(),
        _ => {
            return Err(syn::Error::new_spanned(name, "`NativeProps` requires a struct with named fields or a unit struct"));
        }
    };
    if let Some(field) = fields.get(u128::BITS as usize) {
        return Err(syn::Error::new_spanned(field, "`NativeProps` supports at most 128 fields"));
    }

    let crate_path = crate_path(input)?;
    let mask = generated_ident(format!("__OctaraNativePropsMaskFor{}", name.unraw()), &input.generics);
    let other = generated_ident("__octara_other".to_owned(), &input.generics);
    let mask_value = generated_ident("__octara_mask".to_owned(), &input.generics);
    let (parameters, arguments, constraints) = input.generics.split_for_impl();
    let mut bounded = input.generics.clone();
    let predicates = &mut bounded.make_where_clause().predicates;
    predicates
        .push(parse_quote!(Self: ::core::clone::Clone + ::core::cmp::PartialEq + ::core::marker::Send + ::core::marker::Sync + 'static));

    let mut constants = Vec::with_capacity(fields.len());
    let mut comparisons = Vec::with_capacity(fields.len());
    let mut constant_names = HashMap::new();
    let mut all_bits = 0;
    for (index, field) in fields.iter().enumerate() {
        let field_name = field.ident.as_ref().expect("named field");
        let constant = constant_ident(field_name)?;
        if let Some(previous) = constant_names.insert(constant.to_string(), field_name) {
            return Err(syn::Error::new_spanned(
                field_name,
                format!("fields `{previous}` and `{field_name}` generate the same `NativeProps` constant `{constant}`"),
            ));
        }

        let ty = &field.ty;
        predicates.push(parse_quote_spanned!(field_name.span()=> #ty: ::core::cmp::PartialEq));
        let bit = 1u128 << index;
        all_bits |= bit;
        let doc = format!("Mask for the `{field_name}` field.");
        constants.push(quote! {
            #[doc = #doc]
            pub const #constant: #mask = #mask(#bit);
        });
        comparisons.push(quote! {
            ((!::core::cmp::PartialEq::eq(&self.#field_name, &#other.#field_name) as ::core::primitive::u128) << #index)
        });
    }
    let changed_bits = if comparisons.is_empty() { quote!(0) } else { quote!(#(#comparisons)|*) };
    let (bounded_parameters, _, bounded_constraints) = bounded.split_for_impl();

    Ok(quote! {
        const _: () = {
            #[doc(hidden)]
            #[derive(::core::fmt::Debug, ::core::clone::Clone, ::core::marker::Copy, ::core::cmp::PartialEq, ::core::cmp::Eq)]
            #visibility struct #mask(::core::primitive::u128);

            impl ::core::ops::BitAnd for #mask {
                type Output = Self;

                fn bitand(self, rhs: Self) -> Self {
                    Self(self.0 & rhs.0)
                }
            }

            impl ::core::ops::BitOr for #mask {
                type Output = Self;

                fn bitor(self, rhs: Self) -> Self {
                    Self(self.0 | rhs.0)
                }
            }

            impl #parameters #name #arguments #constraints {
                #(#constants)*
            }

            impl #bounded_parameters #crate_path::module::NativeProps for #name #arguments #bounded_constraints {
                type Mask = #mask;

                fn diff_mask(&self, #other: &Self) -> Self::Mask {
                    #mask(#changed_bits)
                }

                fn all_mask() -> Self::Mask {
                    #mask(#all_bits)
                }

                fn is_empty_mask(#mask_value: Self::Mask) -> ::core::primitive::bool {
                    #mask_value.0 == 0
                }
            }
        };
    })
}

fn crate_path(input: &DeriveInput) -> syn::Result<Path> {
    let mut path = None;
    for attr in input.attrs.iter().filter(|attr| attr.path().is_ident("native_props")) {
        attr.parse_nested_meta(|meta| {
            if !meta.path.is_ident("crate") {
                return Err(meta.error("expected `crate = path`"));
            }
            if path.is_some() {
                return Err(meta.error("duplicate `NativeProps` crate path"));
            }
            path = Some(meta.value()?.parse()?);
            Ok(())
        })?;
    }
    Ok(path.unwrap_or_else(|| parse_quote!(::octara)))
}

fn generated_ident(mut name: String, generics: &Generics) -> Ident {
    while generics.params.iter().any(|param| match param {
        GenericParam::Type(param) => param.ident.unraw() == name,
        GenericParam::Const(param) => param.ident.unraw() == name,
        GenericParam::Lifetime(_) => false,
    }) {
        name.push('_');
    }
    Ident::new(&name, Span::mixed_site())
}

fn constant_ident(field_name: &Ident) -> syn::Result<Ident> {
    let field = field_name.unraw().to_string();
    let mut upper_snake = String::new();
    let mut chars = field.chars().peekable();
    let mut previous: Option<char> = None;
    while let Some(ch) = chars.next() {
        let starts_word = ch.is_uppercase()
            && previous.is_some_and(|prev| {
                prev.is_lowercase() || prev.is_numeric() || (prev.is_uppercase() && chars.peek().is_some_and(|next| next.is_lowercase()))
            });
        if starts_word {
            upper_snake.push('_');
        }
        upper_snake.extend(ch.to_uppercase());
        previous = Some(ch);
    }
    let mut constant = syn::parse_str::<Ident>(&upper_snake).map_err(|_| {
        syn::Error::new_spanned(field_name, format!("field cannot generate a `NativeProps` constant named `{upper_snake}`"))
    })?;
    constant.set_span(field_name.span());
    Ok(constant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnoses_unsupported_struct_and_non_struct_inputs() {
        let inputs = [
            parse_quote!(
                struct Tuple(u8);
            ),
            parse_quote!(
                enum Enum {
                    Variant,
                }
            ),
            parse_quote!(union Union { value: u8 }),
        ];

        for input in inputs {
            assert_eq!(expand(&input).unwrap_err().to_string(), "`NativeProps` requires a struct with named fields or a unit struct");
        }
    }

    #[test]
    fn diagnoses_a_field_beyond_the_mask_capacity() {
        let fields = (0..129).map(|index| quote::format_ident!("field_{index}"));
        let input = parse_quote!(struct Wide { #(#fields: u8),* });

        assert_eq!(expand(&input).unwrap_err().to_string(), "`NativeProps` supports at most 128 fields");
    }

    #[test]
    fn diagnoses_colliding_constant_names() {
        let input = parse_quote!(
            struct Collision {
                text_color: u8,
                textColor: u8,
            }
        );

        assert_eq!(
            expand(&input).unwrap_err().to_string(),
            "fields `text_color` and `textColor` generate the same `NativeProps` constant `TEXT_COLOR`"
        );
    }
}
