//! `#[derive(Options)]` on a config struct as written generates the rest of
//! its option handling from one declaration, for Shoal's `config::options`.
use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{
    Attribute, Data, DeriveInput, Error, Expr, Fields, GenericArgument, Ident, LitStr, Path,
    PathArguments, Result, Token, Type, Visibility, parse_macro_input,
};

/// `#[options(resolved = Name)]`, or `Self` when every option resolves as
/// written, names the resolved struct. Each field takes at most one kind
/// and any of the modifiers:
///
/// - no kind: an `Option<T>` a layer sets or omits
/// - `section`: a nested struct that derives `Options`
/// - `named`: a map whose entries replace the same-named entry below whole
/// - `named_sections`: a map of `Options` structs, merged field by field
/// - `list`: a list an empty value leaves to the layer below
/// - `template`: an `Option<String>` a repository value is appended to
/// - `references`: the layer's `same_as` references, which layering follows
///   before it merges, and no option
/// - `default = expr`: the built-in value; an `Option<T>` resolves to `T`
/// - `resolve = path` or `resolve = path -> Type`: converts the merged value,
///   given with the merged struct, into the resolved one
#[proc_macro_derive(Options, attributes(options, option))]
pub fn derive_options(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand(&input)
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn expand(input: &DeriveInput) -> Result<Tokens> {
    let declaration = Declaration::parse(input)?;
    let definition = declaration.resolved_struct();
    let implementation = declaration.implementation();
    Ok(quote!(#definition #implementation))
}

struct Declaration {
    written: Ident,
    visibility: Visibility,
    resolved: Option<Ident>,
    fields: Vec<Field>,
}

impl Declaration {
    fn parse(input: &DeriveInput) -> Result<Self> {
        let resolved = resolved_name(input)?;
        let Data::Struct(data) = &input.data else {
            return Err(Error::new_spanned(input, "Options derives only on structs"));
        };
        let Fields::Named(named) = &data.fields else {
            return Err(Error::new_spanned(input, "Options needs named fields"));
        };
        let fields = named
            .named
            .iter()
            .map(Field::parse)
            .collect::<Result<Vec<_>>>()?;
        if resolved.is_none()
            && let Some(field) = fields.iter().find(|field| field.changes_type())
        {
            return Err(Error::new_spanned(
                &field.ident,
                "this option resolves to another type; name the resolved struct",
            ));
        }
        Ok(Self {
            written: input.ident.clone(),
            visibility: input.vis.clone(),
            resolved,
            fields,
        })
    }

    fn options(&self) -> impl Iterator<Item = &Field> {
        self.fields
            .iter()
            .filter(|field| field.kind != Kind::References)
    }

    fn resolved_type(&self) -> Tokens {
        match &self.resolved {
            Some(name) => quote!(#name),
            None => quote!(Self),
        }
    }

    fn resolved_struct(&self) -> Tokens {
        let Some(name) = &self.resolved else {
            return quote!();
        };
        let fields = self.options().map(Field::resolved_declaration);
        let visibility = &self.visibility;
        let doc = format!("[`{}`] after every layer.", self.written);
        quote! {
            #[doc = #doc]
            #[derive(Debug, Clone, ::serde::Serialize)]
            #visibility struct #name { #(#fields),* }
        }
    }

    fn implementation(&self) -> Tokens {
        let written = &self.written;
        let resolved = self.resolved_type();
        let fields = &self.fields;
        let built_in: Vec<_> = fields.iter().filter_map(Field::built_in).collect();
        let rest =
            (built_in.len() < fields.len()).then(|| quote!(..::core::default::Default::default()));
        let merges = fields.iter().map(Field::merge);
        let bindings = fields.iter().map(|field| &field.ident);
        let conversions = fields.iter().filter_map(Field::conversion);
        let values = self.options().map(Field::resolved_value);
        let entries = fields.iter().map(Field::entries);
        quote! {
            // An expectation would fail on a struct whose fields read them all.
            #[allow(unused_variables, reason = "only some fields read `prefix` and `__layering`")]
            impl crate::config::options::Options for #written {
                type Resolved = #resolved;

                fn built_in() -> Self {
                    Self {
                        #(#built_in,)*
                        #rest
                    }
                }

                // Fields bind by their names, so the layering takes a name no field has.
                fn merge(&mut self, top: Self, __layering: crate::config::options::Merge) {
                    let Self { #(#bindings),* } = top;
                    #(#merges)*
                }

                fn resolve(self, prefix: &str) -> ::anyhow::Result<#resolved> {
                    #(#conversions)*
                    Ok(#resolved { #(#values),* })
                }

                fn entries(
                    prefix: &str,
                    sources: &[(&Self, crate::config::repo::ConfigLayer)],
                    entries: &mut ::std::vec::Vec<crate::config::options::Entry>,
                ) -> ::anyhow::Result<()> {
                    #(#entries)*
                    Ok(())
                }
            }
        }
    }
}

fn resolved_name(input: &DeriveInput) -> Result<Option<Ident>> {
    let mut resolved = None;
    for attribute in input.attrs.iter().filter(|a| a.path().is_ident("options")) {
        attribute.parse_nested_meta(|meta| {
            if !meta.path.is_ident("resolved") {
                return Err(meta.error("expected `resolved = Name`"));
            }
            let value = meta.value()?;
            resolved = Some(if value.peek(Token![Self]) {
                value.parse::<Token![Self]>()?;
                None
            } else {
                Some(value.parse::<Ident>()?)
            });
            Ok(())
        })?;
    }
    resolved.ok_or_else(|| Error::new_spanned(&input.ident, "add #[options(resolved = Name)]"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Scalar,
    Section,
    Named,
    NamedSections,
    List,
    Labels,
    Resources,
    Template,
    References,
}

enum Key {
    Named(String),
    Renamed(String),
    Flatten,
}

struct Field {
    ident: Ident,
    visibility: Visibility,
    ty: Type,
    docs: Vec<Attribute>,
    key: Key,
    kind: Kind,
    default: Option<Expr>,
    resolve: Option<(Path, Option<Type>)>,
}

impl Field {
    fn parse(field: &syn::Field) -> Result<Self> {
        let ident = field
            .ident
            .clone()
            .ok_or_else(|| Error::new_spanned(field, "Options needs named fields"))?;
        let mut parsed = Self {
            key: serde_key(&field.attrs, &ident)?,
            ident,
            visibility: field.vis.clone(),
            ty: field.ty.clone(),
            docs: field
                .attrs
                .iter()
                .filter(|a| a.path().is_ident("doc"))
                .cloned()
                .collect(),
            kind: Kind::Scalar,
            default: None,
            resolve: None,
        };
        for attribute in field.attrs.iter().filter(|a| a.path().is_ident("option")) {
            attribute.parse_nested_meta(|meta| {
                let kind = [
                    ("section", Kind::Section),
                    ("named", Kind::Named),
                    ("named_sections", Kind::NamedSections),
                    ("list", Kind::List),
                    ("labels", Kind::Labels),
                    ("resources", Kind::Resources),
                    ("template", Kind::Template),
                    ("references", Kind::References),
                ]
                .into_iter()
                .find(|(name, _)| meta.path.is_ident(name));
                if let Some((_, kind)) = kind {
                    if parsed.kind != Kind::Scalar {
                        return Err(meta.error("an option takes one kind"));
                    }
                    parsed.kind = kind;
                } else if meta.path.is_ident("default") {
                    parsed.default = Some(meta.value()?.parse()?);
                } else if meta.path.is_ident("resolve") {
                    let path = meta.value()?.parse::<Path>()?;
                    let ty = if meta.input.peek(Token![->]) {
                        meta.input.parse::<Token![->]>()?;
                        Some(meta.input.parse::<Type>()?)
                    } else {
                        None
                    };
                    parsed.resolve = Some((path, ty));
                } else {
                    return Err(meta.error(
                        "expected section, named, named_sections, list, template, \
                         references, default or resolve",
                    ));
                }
                Ok(())
            })?;
        }
        if parsed.kind == Kind::Section && parsed.default.is_some() {
            return Err(Error::new_spanned(
                &parsed.ident,
                "a section's defaults belong on its own fields",
            ));
        }
        if parsed.unwraps_default() {
            option_inner(&parsed.ty)?;
        }
        Ok(parsed)
    }

    fn resolved_declaration(&self) -> Tokens {
        let Self {
            ident, visibility, ..
        } = self;
        let docs = &self.docs;
        let ty = self.resolved_type();
        let serde = match &self.key {
            Key::Flatten => quote!(#[serde(flatten)]),
            Key::Renamed(name) => quote!(#[serde(rename = #name)]),
            Key::Named(_) => quote!(),
        };
        quote!(#(#docs)* #serde #visibility #ident: #ty)
    }

    fn changes_type(&self) -> bool {
        matches!(
            self.kind,
            Kind::Section | Kind::NamedSections | Kind::References
        ) || self.unwraps_default()
            || matches!(self.resolve, Some((_, Some(_))))
    }

    fn unwraps_default(&self) -> bool {
        self.default.is_some() && matches!(self.kind, Kind::Scalar | Kind::Template)
    }

    fn resolved_type(&self) -> Tokens {
        if let Some((_, Some(ty))) = &self.resolve {
            return quote!(#ty);
        }
        self.kind_type()
    }

    fn kind_type(&self) -> Tokens {
        let ty = &self.ty;
        if self.kind == Kind::Section {
            quote!(<#ty as crate::config::options::Options>::Resolved)
        } else if self.kind == Kind::NamedSections {
            quote!(<#ty as crate::config::options::SectionMap>::Resolved)
        } else if self.unwraps_default() {
            let inner = option_inner(ty).expect("checked while parsing");
            quote!(#inner)
        } else {
            quote!(#ty)
        }
    }

    fn key(&self) -> Tokens {
        match &self.key {
            Key::Named(name) | Key::Renamed(name) => {
                quote!(crate::config::options::key(prefix, #name))
            }
            Key::Flatten => quote!(prefix.to_owned()),
        }
    }

    fn built_in(&self) -> Option<Tokens> {
        let ident = &self.ident;
        let ty = &self.ty;
        if self.kind == Kind::Section {
            return Some(quote!(#ident: <#ty as crate::config::options::Options>::built_in()));
        }
        let default = self.default.as_ref()?;
        Some(if self.unwraps_default() {
            quote!(#ident: ::core::option::Option::Some(#default))
        } else {
            quote!(#ident: #default)
        })
    }

    fn merge(&self) -> Tokens {
        let ident = &self.ident;
        match self.kind {
            Kind::Scalar => quote!(crate::config::options::scalar(&mut self.#ident, #ident);),
            Kind::Section => quote! {
                crate::config::options::Options::merge(&mut self.#ident, #ident, __layering);
            },
            Kind::Named | Kind::Labels => quote!(self.#ident.extend(#ident);),
            Kind::NamedSections => quote! {
                crate::config::options::named_sections(&mut self.#ident, #ident, __layering);
            },
            Kind::Resources => quote!(crate::resources::merge(&mut self.#ident, #ident);),
            Kind::List => quote!(crate::config::options::list(&mut self.#ident, #ident);),
            Kind::Template => {
                quote!(crate::config::options::template(&mut self.#ident, #ident, __layering);)
            }
            Kind::References => quote!(),
        }
    }

    fn kind_value(&self, source: Tokens) -> Tokens {
        let key = self.key();
        match self.kind {
            Kind::Section => quote!(crate::config::options::Options::resolve(#source, &#key)?),
            Kind::NamedSections => {
                quote!(crate::config::options::resolve_sections(#source, &#key)?)
            }
            _ if self.unwraps_default() => {
                quote!(crate::config::options::required(#source, &#key)?)
            }
            _ => source,
        }
    }

    // Binds the converted value while `self` is still whole for the
    // conversion to read.
    fn conversion(&self) -> Option<Tokens> {
        let (path, _) = self.resolve.as_ref()?;
        let ident = &self.ident;
        let value = self.kind_value(quote!(::core::clone::Clone::clone(&self.#ident)));
        let binding = converted(ident);
        Some(quote!(let #binding = #path(#value, &self)?;))
    }

    fn resolved_value(&self) -> Tokens {
        let ident = &self.ident;
        if self.resolve.is_some() {
            let binding = converted(ident);
            return quote!(#ident: #binding);
        }
        let value = self.kind_value(quote!(self.#ident));
        quote!(#ident: #value)
    }

    fn entries(&self) -> Tokens {
        let ident = &self.ident;
        let ty = &self.ty;
        let key = self.key();
        let sources = quote!(&crate::config::options::project(sources, |config| &config.#ident));
        match self.kind {
            Kind::Scalar => {
                quote!(crate::config::options::scalar_entry(#key, #sources, entries)?;)
            }
            Kind::Section => quote! {
                <#ty as crate::config::options::Options>::entries(&#key, #sources, entries)?;
            },
            Kind::Resources => {
                quote!(crate::config::options::resource_entries(&#key, #sources, entries)?;)
            }
            Kind::Named => {
                quote!(crate::config::options::named_entries(&#key, #sources, entries)?;)
            }
            Kind::NamedSections => {
                quote!(crate::config::options::section_entries(&#key, #sources, entries)?;)
            }
            Kind::Labels => quote!(crate::config::options::label_entry(#key,#sources, entries)?;),
            Kind::List => quote!(crate::config::options::list_entry(#key, #sources, entries)?;),
            Kind::Template => {
                quote!(crate::config::options::template_entry(#key, #sources, entries)?;)
            }
            Kind::References => quote!(),
        }
    }
}

fn converted(ident: &Ident) -> Ident {
    format_ident!("__resolved_{ident}")
}

fn serde_key(attributes: &[Attribute], ident: &Ident) -> Result<Key> {
    let mut key = Key::Named(ident.to_string());
    for attribute in attributes.iter().filter(|a| a.path().is_ident("serde")) {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("flatten") {
                key = Key::Flatten;
            } else if meta.path.is_ident("rename") {
                key = Key::Renamed(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.input.peek(Token![=]) {
                meta.value()?.parse::<Expr>()?;
            } else if meta.input.peek(syn::token::Paren) {
                meta.input.parse::<proc_macro2::Group>()?;
            }
            Ok(())
        })?;
    }
    Ok(key)
}

fn option_inner(ty: &Type) -> Result<&Type> {
    let error = || Error::new_spanned(ty, "a default on this kind needs an Option<T> field");
    let Type::Path(path) = ty else {
        return Err(error());
    };
    let segment = path.path.segments.last().ok_or_else(error)?;
    if segment.ident != "Option" {
        return Err(error());
    }
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return Err(error());
    };
    match arguments.args.first() {
        Some(GenericArgument::Type(inner)) => Ok(inner),
        _ => Err(Error::new(
            Span::call_site(),
            "Option needs a type argument",
        )),
    }
}
