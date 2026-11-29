//! The attribute that gives each interface a subsystem of Shoal's daemon
//! declares a stand-in for the tests that do not supply it, as
//! `docs/design/daemon.md` describes.
use proc_macro::TokenStream;
use proc_macro2::TokenStream as Tokens;
use quote::quote;
use syn::{Error, FnArg, ItemTrait, Pat, PatWild, Result, Signature, TraitItem, parse_macro_input};

/// `#[interface]` on a trait implements it, under `cfg(test)` or the
/// crate's `test-support` feature, for `shoal_daemon_base::Absent`. Each
/// method without a default body panics, naming the trait and the method,
/// so a test that reaches an interface it did not supply fails there.
#[proc_macro_attribute]
pub fn interface(attribute: TokenStream, item: TokenStream) -> TokenStream {
    if !attribute.is_empty() {
        let attribute = Tokens::from(attribute);
        return Error::new_spanned(attribute, "`#[interface]` takes no arguments")
            .into_compile_error()
            .into();
    }
    let definition = parse_macro_input!(item as ItemTrait);
    let absent = absent(&definition).unwrap_or_else(Error::into_compile_error);
    quote!(#definition #absent).into()
}

fn absent(definition: &ItemTrait) -> Result<Tokens> {
    let name = &definition.ident;
    let methods = definition
        .items
        .iter()
        .filter_map(|item| match item {
            TraitItem::Fn(method) if method.default.is_some() => None,
            TraitItem::Fn(method) => Some(Ok(panicking(name, &method.sig))),
            other => Some(Err(Error::new_spanned(
                other,
                "an interface has only methods",
            ))),
        })
        .collect::<Result<Vec<_>>>()?;
    let (generics, arguments, bounds) = definition.generics.split_for_impl();
    Ok(quote! {
        #[cfg(any(test, feature = "test-support"))]
        impl #generics #name #arguments for ::shoal_daemon_base::Absent #bounds {
            #(#methods)*
        }
    })
}

/// `signature` with a body that panics, its arguments unbound.
fn panicking(name: &syn::Ident, signature: &Signature) -> Tokens {
    let mut signature = signature.clone();
    for input in &mut signature.inputs {
        if let FnArg::Typed(typed) = input {
            *typed.pat = Pat::Wild(PatWild {
                attrs: Vec::new(),
                underscore_token: Default::default(),
            });
        }
    }
    let message = format!(
        "{name}::{} is absent: the test supplies no {name}",
        signature.ident
    );
    quote! {
        #signature {
            ::core::panic!(#message)
        }
    }
}
