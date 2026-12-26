//! Expansion for `#[derive(OpenApiErrors)]`.

use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::ParseStream;
use syn::{
    Attribute, Data, DeriveInput, Expr, Fields, GenericParam, Ident, Lit, LitStr, Token, Type,
};

use crate::attrs::extract_doc_comment;

#[derive(Clone)]
enum StatusSpec {
    Code(u16),
    Expr(Box<Expr>),
}

impl StatusSpec {
    fn to_u16_tokens(&self) -> TokenStream {
        match self {
            Self::Code(code) => quote!(#code),
            Self::Expr(expr) => {
                quote!(::laravel_rust_openapi_doc::__private::StatusCode::as_u16(&(#expr)))
            }
        }
    }
}

#[derive(Default)]
struct ErrorAttrs {
    status: Option<StatusSpec>,
    error_detail: Option<String>,
    transparent: bool,
    error_type: Option<String>,
    openapi_detail: Option<String>,
    openapi_description: Option<String>,
    example_name: Option<String>,
    body: Option<Box<Type>>,
    content_type: Option<String>,
    skip: bool,
    flatten: bool,
    internal: bool,
}

impl ErrorAttrs {
    fn parse(attrs: &[Attribute], allow_variant_only: bool) -> syn::Result<Self> {
        let mut out = Self::default();
        let mut has_status_attr = false;
        let mut has_error_type_attr = false;

        for attr in attrs {
            if attr.path().is_ident("status") {
                if has_status_attr || out.status.is_some() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "duplicate `#[status(...)]` attribute",
                    ));
                }
                let expr: Expr = attr.parse_args()?;
                out.status = Some(parse_status_expr(expr)?);
                has_status_attr = true;
            } else if attr.path().is_ident("error_type") {
                if has_error_type_attr || out.error_type.is_some() {
                    return Err(syn::Error::new_spanned(
                        attr,
                        "duplicate `#[error_type(...)]` / `#[openapi(type = ...)]` attribute",
                    ));
                }
                let lit: LitStr = attr.parse_args()?;
                out.error_type = Some(lit.value());
                has_error_type_attr = true;
            } else if attr.path().is_ident("error") {
                parse_thiserror_attr(attr, &mut out);
            } else if attr.path().is_ident("openapi") {
                attr.parse_args_with(|input: ParseStream<'_>| {
                    parse_openapi_error_args(input, &mut out, allow_variant_only)
                })?;
            }
        }

        if out.skip && out.flatten {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "`#[openapi(skip)]` and `#[openapi(flatten)]` cannot be combined on the same variant",
            ));
        }

        if out.internal && out.skip {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "`#[openapi(internal)]` and `#[openapi(skip)]` cannot be combined on the same variant",
            ));
        }

        if out.internal && out.flatten {
            return Err(syn::Error::new(
                proc_macro2::Span::call_site(),
                "`#[openapi(internal)]` and `#[openapi(flatten)]` cannot be combined on the same variant",
            ));
        }

        Ok(out)
    }
}

fn parse_status_expr(expr: Expr) -> syn::Result<StatusSpec> {
    if let Expr::Lit(literal) = &expr {
        if let Lit::Int(number) = &literal.lit {
            let code: u16 = number.base10_parse()?;
            if !(100..=999).contains(&code) {
                return Err(syn::Error::new_spanned(
                    number,
                    format!("`{code}` is not a valid HTTP status code (expected 100..=999)"),
                ));
            }
            return Ok(StatusSpec::Code(code));
        }
        return Err(syn::Error::new_spanned(
            literal,
            "give the status as an integer or `StatusCode`, such as `#[status(401)]` or `#[status(StatusCode::CONFLICT)]`",
        ));
    }
    Ok(StatusSpec::Expr(Box::new(expr)))
}

fn parse_thiserror_attr(attr: &Attribute, out: &mut ErrorAttrs) {
    let _ = attr.parse_args_with(|input: ParseStream<'_>| {
        if input.peek(LitStr) {
            let lit: LitStr = input.parse()?;
            out.error_detail = Some(lit.value());
        } else if input.peek(Ident) {
            let ident: Ident = input.parse()?;
            if ident == "transparent" {
                out.transparent = true;
            }
        }
        // Consume any remaining format arguments (e.g. `#[error("bad {0}", .0)]`).
        let _ = input.parse::<TokenStream>();
        Ok(())
    });
}

fn parse_openapi_error_args(
    input: ParseStream<'_>,
    out: &mut ErrorAttrs,
    allow_variant_only: bool,
) -> syn::Result<()> {
    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "skip" => {
                if !allow_variant_only {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`#[openapi(skip)]` is only valid on enum variants",
                    ));
                }
                out.skip = true;
            }
            "flatten" => {
                if !allow_variant_only {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`#[openapi(flatten)]` is only valid on enum variants",
                    ));
                }
                out.flatten = true;
            }
            "internal" => {
                if !allow_variant_only {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`#[openapi(internal)]` is only valid on enum variants",
                    ));
                }
                out.internal = true;
            }
            "type" => {
                if out.error_type.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "duplicate `type` / `#[error_type(...)]` specification",
                    ));
                }
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                out.error_type = Some(lit.value());
            }
            "status" => {
                if out.status.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "duplicate `status` / `#[status(...)]` specification",
                    ));
                }
                input.parse::<Token![=]>()?;
                let expr: Expr = input.parse()?;
                out.status = Some(parse_status_expr(expr)?);
            }
            "detail" => {
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                out.openapi_detail = Some(lit.value());
            }
            "description" => {
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                out.openapi_description = Some(lit.value());
            }
            "example_name" => {
                if !allow_variant_only {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`#[openapi(example_name = ...)]` is only valid on enum variants",
                    ));
                }
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                out.example_name = Some(lit.value());
            }
            "body" => {
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                out.body = Some(Box::new(ty));
            }
            "content_type" => {
                input.parse::<Token![=]>()?;
                let lit: LitStr = input.parse()?;
                out.content_type = Some(lit.value());
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `#[openapi(...)]` attribute `{other}` on `OpenApiErrors`"),
                ));
            }
        }

        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }
    Ok(())
}

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let container = ErrorAttrs::parse(&input.attrs, false)?;
    let container_doc = container
        .openapi_description
        .clone()
        .or_else(|| extract_doc_comment(&input.attrs));

    let mut generics = input.generics.clone();
    for param in &mut generics.params {
        if let GenericParam::Type(tp) = param {
            tp.bounds.push(syn::parse_quote!('static));
        }
    }
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let (variant_stmts, error_type_body) = match &input.data {
        Data::Struct(_) => {
            let status_tokens = container
                .status
                .as_ref()
                .map_or_else(|| quote!(500u16), StatusSpec::to_u16_tokens);
            let name = ident.to_string();
            let detail = container
                .openapi_detail
                .as_deref()
                .or(container.error_detail.as_deref());
            let error_type = container.error_type.as_deref();
            let description = container_doc.as_deref();
            let stmt = build_variant_push_stmt(
                &status_tokens,
                &name,
                detail,
                error_type,
                description,
                container.body.as_deref(),
                container.content_type.as_deref(),
            );
            let et_body = if let Some(et) = error_type {
                quote!(::core::option::Option::Some(#et))
            } else {
                quote!(::core::option::Option::None)
            };
            (vec![stmt], et_body)
        }
        Data::Enum(data) => {
            let mut stmts = Vec::new();
            let mut match_arms = Vec::new();

            for variant in &data.variants {
                let v_ident = &variant.ident;
                let v_attrs = ErrorAttrs::parse(&variant.attrs, true)?;

                if v_attrs.skip {
                    let pat = match variant.fields {
                        Fields::Named(_) => quote!(Self::#v_ident { .. }),
                        Fields::Unnamed(_) => quote!(Self::#v_ident(..)),
                        Fields::Unit => quote!(Self::#v_ident),
                    };
                    match_arms.push(quote!(#pat => ::core::option::Option::None,));
                    continue;
                }

                if v_attrs.flatten {
                    let (field_ty, match_arm) =
                        extract_single_field_delegate(v_ident, &variant.fields)?;
                    stmts.push(quote! {
                        __out.extend(<#field_ty as ::laravel_rust_openapi_doc::OpenApiErrors>::openapi_errors());
                    });
                    match_arms.push(match_arm);
                    continue;
                }

                if v_attrs.internal {
                    let status_tokens = v_attrs
                        .status
                        .as_ref()
                        .map_or_else(|| quote!(500u16), StatusSpec::to_u16_tokens);
                    let name = v_attrs
                        .example_name
                        .clone()
                        .unwrap_or_else(|| v_ident.to_string());
                    let detail = v_attrs.openapi_detail.as_deref().or(Some("Server Error"));
                    let effective_error_type = v_attrs.error_type.as_deref();
                    let v_doc = v_attrs
                        .openapi_description
                        .clone()
                        .or_else(|| extract_doc_comment(&variant.attrs))
                        .or_else(|| Some("Internal Server Error".to_owned()));

                    stmts.push(build_variant_push_stmt(
                        &status_tokens,
                        &name,
                        detail,
                        effective_error_type,
                        v_doc.as_deref(),
                        v_attrs.body.as_deref(),
                        v_attrs.content_type.as_deref(),
                    ));

                    let pat = match variant.fields {
                        Fields::Named(_) => quote!(Self::#v_ident { .. }),
                        Fields::Unnamed(_) => quote!(Self::#v_ident(..)),
                        Fields::Unit => quote!(Self::#v_ident),
                    };
                    let et_expr = if let Some(et) = effective_error_type {
                        quote!(::core::option::Option::Some(#et))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    match_arms.push(quote!(#pat => #et_expr,));
                    continue;
                }

                let effective_error_type = v_attrs
                    .error_type
                    .as_deref()
                    .or(container.error_type.as_deref());

                // Transparent wrapper without an explicit `#[status(...)]` delegates to the inner
                // error type's registered `OpenApiErrors` (if any) without requiring a trait bound.
                if v_attrs.transparent
                    && v_attrs.status.is_none()
                    && container.status.is_none()
                    && input.generics.params.is_empty()
                    && let Some(field_ty) = single_field_type(&variant.fields)
                {
                    stmts.push(quote! {
                        if let ::core::option::Option::Some(__nested) =
                            ::laravel_rust_openapi_doc::errors::find_error_variants(
                                ::core::any::TypeId::of::<#field_ty>(),
                            )
                        {
                            __out.extend(__nested);
                        }
                    });
                    let pat = match variant.fields {
                        Fields::Named(_) => quote!(Self::#v_ident { .. }),
                        Fields::Unnamed(_) => quote!(Self::#v_ident(..)),
                        Fields::Unit => quote!(Self::#v_ident),
                    };
                    let et_expr = if let Some(et) = effective_error_type {
                        quote!(::core::option::Option::Some(#et))
                    } else {
                        quote!(::core::option::Option::None)
                    };
                    match_arms.push(quote!(#pat => #et_expr,));
                    continue;
                }

                let status_tokens = v_attrs
                    .status
                    .as_ref()
                    .or(container.status.as_ref())
                    .map_or_else(|| quote!(500u16), StatusSpec::to_u16_tokens);
                let name = v_attrs
                    .example_name
                    .clone()
                    .unwrap_or_else(|| v_ident.to_string());
                let detail = v_attrs
                    .openapi_detail
                    .as_deref()
                    .or(v_attrs.error_detail.as_deref());
                let v_doc = v_attrs
                    .openapi_description
                    .clone()
                    .or_else(|| extract_doc_comment(&variant.attrs));
                let body = v_attrs.body.as_deref().or(container.body.as_deref());
                let content_type = v_attrs
                    .content_type
                    .as_deref()
                    .or(container.content_type.as_deref());

                stmts.push(build_variant_push_stmt(
                    &status_tokens,
                    &name,
                    detail,
                    effective_error_type,
                    v_doc.as_deref(),
                    body,
                    content_type,
                ));

                let pat = match variant.fields {
                    Fields::Named(_) => quote!(Self::#v_ident { .. }),
                    Fields::Unnamed(_) => quote!(Self::#v_ident(..)),
                    Fields::Unit => quote!(Self::#v_ident),
                };
                let et_expr = if let Some(et) = effective_error_type {
                    quote!(::core::option::Option::Some(#et))
                } else {
                    quote!(::core::option::Option::None)
                };
                match_arms.push(quote!(#pat => #et_expr,));
            }

            let et_body = if data.variants.is_empty() {
                quote!(match *self {})
            } else {
                quote! {
                    match self {
                        #(#match_arms)*
                    }
                }
            };

            (stmts, et_body)
        }
        Data::Union(_) => {
            return Err(syn::Error::new_spanned(
                ident,
                "`#[derive(OpenApiErrors)]` does not support unions",
            ));
        }
    };

    let inventory_registrations = if input.generics.params.is_empty() {
        quote! {
            ::laravel_rust_openapi_doc::__private::inventory::submit! {
                ::laravel_rust_openapi_doc::errors::OpenApiErrorsLookup {
                    type_id: || ::core::any::TypeId::of::<#ident>(),
                    variants: <#ident as ::laravel_rust_openapi_doc::OpenApiErrors>::openapi_errors,
                }
            }

            ::laravel_rust_openapi_doc::__private::inventory::submit! {
                ::laravel_rust_openapi_doc::errors::RuntimeErrorTypeLookup {
                    error_type_of: |__err| {
                        use ::laravel_rust_openapi_doc::__private::{
                            ErrorTypeProbe, FallbackRuntimeErrorType as _,
                            LookupRuntimeErrorType as _,
                        };
                        (&&ErrorTypeProbe::<#ident>(::core::marker::PhantomData))
                            .error_type_of(__err)
                    },
                }
            }
        }
    } else {
        TokenStream::new()
    };

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::laravel_rust_openapi_doc::OpenApiErrors for #ident #ty_generics #where_clause {
            fn openapi_errors() -> ::std::vec::Vec<::laravel_rust_openapi_doc::OpenApiErrorVariant> {
                let mut __out = ::std::vec::Vec::new();
                #(#variant_stmts)*
                __out
            }

            fn error_type(&self) -> ::core::option::Option<&'static str> {
                #error_type_body
            }
        }

        #inventory_registrations
    })
}

fn single_field_type(fields: &Fields) -> Option<&Type> {
    match fields {
        Fields::Unnamed(u) if u.unnamed.len() == 1 => Some(&u.unnamed[0].ty),
        Fields::Named(n) if n.named.len() == 1 => Some(&n.named[0].ty),
        _ => None,
    }
}

fn extract_single_field_delegate<'a>(
    v_ident: &Ident,
    fields: &'a Fields,
) -> syn::Result<(&'a Type, TokenStream)> {
    match fields {
        Fields::Unnamed(u) if u.unnamed.len() == 1 => {
            let ty = &u.unnamed[0].ty;
            let arm = quote! {
                Self::#v_ident(__inner) => {
                    <#ty as ::laravel_rust_openapi_doc::OpenApiErrors>::error_type(__inner)
                }
            };
            Ok((ty, arm))
        }
        Fields::Named(n) if n.named.len() == 1 => {
            let field = &n.named[0];
            let field_ident = field.ident.as_ref().expect("named field has ident");
            let ty = &field.ty;
            let arm = quote! {
                Self::#v_ident { #field_ident } => {
                    <#ty as ::laravel_rust_openapi_doc::OpenApiErrors>::error_type(#field_ident)
                }
            };
            Ok((ty, arm))
        }
        _ => Err(syn::Error::new_spanned(
            v_ident,
            "`#[openapi(flatten)]` requires a single-field tuple or struct variant",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn build_variant_push_stmt(
    status_tokens: &TokenStream,
    name: &str,
    detail: Option<&str>,
    error_type: Option<&str>,
    description: Option<&str>,
    body: Option<&Type>,
    content_type: Option<&str>,
) -> TokenStream {
    let set_detail = detail.map(|d| quote!(.detail(#d)));
    let set_error_type = error_type.map(|t| quote!(.error_type(#t)));
    let set_description = description.map(|d| quote!(.description(#d)));
    let set_body = body.map(
        |ty| quote!(.body_schema(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref)),
    );
    let set_content_type = content_type.map(|ct| quote!(.content_type(#ct)));

    quote! {
        __out.push(
            ::laravel_rust_openapi_doc::OpenApiErrorVariant::new(#status_tokens, #name)
                #set_detail
                #set_error_type
                #set_description
                #set_body
                #set_content_type,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_enum_with_status_error_and_error_type() {
        let input: DeriveInput = syn::parse_quote! {
            pub enum RunnerPairingError {
                #[error("Invalid pairing poll secret.")]
                #[status(401)]
                #[error_type("INVALID_POLL_SECRET")]
                InvalidPollSecret,

                #[error("This pairing code has expired.")]
                #[status(410)]
                Expired,

                #[error("This pairing request has already been approved.")]
                #[status(StatusCode::CONFLICT)]
                #[openapi(type = "ALREADY_APPROVED")]
                AlreadyApproved,

                #[error("Internal error")]
                #[openapi(skip)]
                Internal,
            }
        };

        let rendered = expand(&input)
            .expect("valid OpenApiErrors enum")
            .to_string();
        assert!(rendered.contains("INVALID_POLL_SECRET"));
        assert!(rendered.contains("Invalid pairing poll secret."));
        assert!(rendered.contains("ALREADY_APPROVED"));
        assert!(rendered.contains("StatusCode :: CONFLICT"));
        assert!(rendered.contains("OpenApiErrorsLookup"));
        assert!(rendered.contains("RuntimeErrorTypeLookup"));
        assert!(!rendered.contains("Internal error"));
    }

    #[test]
    fn rejects_invalid_status_and_conflicting_type() {
        let bad_status: DeriveInput = syn::parse_quote! {
            #[status(42)]
            pub struct BadStatus;
        };
        assert!(
            expand(&bad_status)
                .unwrap_err()
                .to_string()
                .contains("not a valid HTTP status code")
        );

        let dup_type: DeriveInput = syn::parse_quote! {
            pub enum DupType {
                #[status(401)]
                #[error_type("A")]
                #[openapi(type = "B")]
                One,
            }
        };
        assert!(
            expand(&dup_type)
                .unwrap_err()
                .to_string()
                .contains("duplicate")
        );
    }

    #[test]
    fn expands_internal_variant_with_safe_defaults_and_ignores_thiserror_format() {
        let input: DeriveInput = syn::parse_quote! {
            pub enum RunnerPairingError {
                #[error("Invalid pairing poll secret.")]
                #[status(401)]
                #[error_type("INVALID_POLL_SECRET")]
                InvalidPollSecret,

                #[error("{0}")]
                #[openapi(internal)]
                Internal(laravel::Error),

                #[error(transparent)]
                #[openapi(internal)]
                TransparentInternal(laravel::Error),
            }
        };

        let rendered = expand(&input)
            .expect("valid OpenApiErrors enum with internal variants")
            .to_string();
        assert!(rendered.contains("500u16 , \"Internal\""));
        assert!(rendered.contains("500u16 , \"TransparentInternal\""));
        assert!(rendered.contains(". detail (\"Server Error\")"));
        assert!(rendered.contains(". description (\"Internal Server Error\")"));
        assert!(!rendered.contains("{0}"));
        assert!(!rendered.contains("find_error_variants"));
        assert!(rendered.contains("Self :: Internal (..) => :: core :: option :: Option :: None"));
        assert!(
            rendered.contains(
                "Self :: TransparentInternal (..) => :: core :: option :: Option :: None"
            )
        );
    }

    #[test]
    fn expands_internal_variant_without_thiserror_attribute() {
        let input: DeriveInput = syn::parse_quote! {
            pub enum ManualDisplayError {
                #[openapi(internal)]
                Unexpected,
            }
        };

        let rendered = expand(&input)
            .expect("valid OpenApiErrors enum without #[error(...)]")
            .to_string();
        assert!(rendered.contains("500u16 , \"Unexpected\""));
        assert!(rendered.contains(". detail (\"Server Error\")"));
        assert!(rendered.contains(". description (\"Internal Server Error\")"));
        assert!(rendered.contains("Self :: Unexpected => :: core :: option :: Option :: None"));
    }

    #[test]
    fn expands_internal_variant_respecting_explicit_overrides() {
        let input: DeriveInput = syn::parse_quote! {
            pub enum OverrideError {
                #[error("{0}")]
                #[openapi(
                    internal,
                    status = 503,
                    detail = "Service temporarily unavailable.",
                    description = "Upstream dependency failure.",
                    type = "UPSTREAM_FAILURE",
                    example_name = "UpstreamUnavailable",
                    body = CustomErrorDto,
                    content_type = "application/vnd.error+json"
                )]
                Upstream(laravel::Error),

                /// Unexpected storage failure.
                #[error("{0}")]
                #[status(502)]
                #[openapi(internal)]
                Storage(laravel::Error),
            }
        };

        let rendered = expand(&input)
            .expect("valid OpenApiErrors enum with internal overrides")
            .to_string();
        assert!(!rendered.contains("{0}"));
        assert!(rendered.contains("503u16 , \"UpstreamUnavailable\""));
        assert!(rendered.contains(". detail (\"Service temporarily unavailable.\")"));
        assert!(rendered.contains(". description (\"Upstream dependency failure.\")"));
        assert!(rendered.contains(". error_type (\"UPSTREAM_FAILURE\")"));
        assert!(rendered.contains("CustomErrorDto"));
        assert!(rendered.contains(". content_type (\"application/vnd.error+json\")"));
        assert!(rendered.contains(
            "Self :: Upstream (..) => :: core :: option :: Option :: Some (\"UPSTREAM_FAILURE\")"
        ));

        assert!(rendered.contains("502u16 , \"Storage\""));
        assert!(rendered.contains(". detail (\"Server Error\")"));
        assert!(rendered.contains(". description (\"Unexpected storage failure.\")"));
        assert!(rendered.contains("Self :: Storage (..) => :: core :: option :: Option :: None"));
    }

    #[test]
    fn internal_variant_does_not_inherit_container_status_or_error_type() {
        let input: DeriveInput = syn::parse_quote! {
            #[status(400)]
            #[error_type("CONTAINER_CODE")]
            pub enum ContainerDefaultsError {
                #[error("Bad payload.")]
                BadPayload,

                #[error("{0}")]
                #[openapi(internal)]
                Internal(laravel::Error),
            }
        };

        let rendered = expand(&input)
            .expect("valid OpenApiErrors enum with container defaults")
            .to_string();
        assert!(rendered.contains("400u16 , \"BadPayload\""));
        assert!(rendered.contains("500u16 , \"Internal\""));
        assert!(rendered.contains(
            "Self :: BadPayload => :: core :: option :: Option :: Some (\"CONTAINER_CODE\")"
        ));
        assert!(rendered.contains("Self :: Internal (..) => :: core :: option :: Option :: None"));
        // Container error_type must only appear on BadPayload, not on Internal
        assert_eq!(rendered.matches("CONTAINER_CODE").count(), 2);
    }

    #[test]
    fn rejects_invalid_internal_attribute_usage() {
        let on_struct: DeriveInput = syn::parse_quote! {
            #[openapi(internal)]
            pub struct InternalStruct;
        };
        assert!(
            expand(&on_struct)
                .unwrap_err()
                .to_string()
                .contains("only valid on enum variants")
        );

        let on_enum_container: DeriveInput = syn::parse_quote! {
            #[openapi(internal)]
            pub enum InternalEnum {
                One,
            }
        };
        assert!(
            expand(&on_enum_container)
                .unwrap_err()
                .to_string()
                .contains("only valid on enum variants")
        );

        let with_skip: DeriveInput = syn::parse_quote! {
            pub enum InternalSkip {
                #[openapi(internal, skip)]
                Internal(laravel::Error),
            }
        };
        assert!(
            expand(&with_skip)
                .unwrap_err()
                .to_string()
                .contains("cannot be combined")
        );

        let with_flatten: DeriveInput = syn::parse_quote! {
            pub enum InternalFlatten {
                #[openapi(internal, flatten)]
                Internal(laravel::Error),
            }
        };
        assert!(
            expand(&with_flatten)
                .unwrap_err()
                .to_string()
                .contains("cannot be combined")
        );
    }
}
