//! Expansion for the `#[openapi_middleware(...)]` attribute macro on Laravel middleware structs,
//! `RequestGuard` structs, and manual `impl OpenApiMiddleware for ...` blocks.

use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, Item, ItemImpl, LitStr, Token, Type, parenthesized};

use crate::operation_attr::{
    ParameterArg, ResponseArg, ResponseHeaderArg, expand_parameter_stmt,
    expand_response_header_value_expr, expand_response_stmt, parse_bool_flag_or_kv,
    parse_parameter_arg, parse_response_arg, parse_response_header_with_optional_status,
};

struct MiddlewareArgs {
    security_schemes: Vec<SecuritySchemeArg>,
    security: Vec<String>,
    unauthorized_response: Option<bool>,
    parameters: Vec<ParameterArg>,
    responses: Vec<ResponseArg>,
    response_headers: Vec<(Option<String>, ResponseHeaderArg)>,
    errors: Vec<Type>,
}

struct SecuritySchemeArg {
    name: String,
    kind: SecuritySchemeKind,
    summary: Option<String>,
    description: Option<String>,
    bearer_format: Option<String>,
}

enum SecuritySchemeKind {
    Bearer,
    BearerJwt,
    Basic,
    Http(String),
    ApiKeyHeader(String),
    ApiKeyQuery(String),
    ApiKeyCookie(String),
    OpenIdConnect(String),
    MutualTls,
    Ref(String),
}

impl Parse for MiddlewareArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut out = Self {
            security_schemes: Vec::new(),
            security: Vec::new(),
            unauthorized_response: None,
            parameters: Vec::new(),
            responses: Vec::new(),
            response_headers: Vec::new(),
            errors: Vec::new(),
        };

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "security_scheme" => {
                    let content;
                    parenthesized!(content in input);
                    out.security_schemes
                        .push(parse_security_scheme_arg(&content)?);
                }
                "security" => {
                    let content;
                    parenthesized!(content in input);
                    let list = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                    out.security.extend(list.into_iter().map(|s| s.value()));
                }
                "unauthorized_response" => {
                    out.unauthorized_response = Some(parse_bool_flag_or_kv(input)?);
                }
                "no_unauthorized_response" => {
                    out.unauthorized_response = Some(false);
                }
                "parameter" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters.push(parse_parameter_arg(&content, None)?);
                }
                "header" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters
                        .push(parse_parameter_arg(&content, Some("Header"))?);
                }
                "query" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters
                        .push(parse_parameter_arg(&content, Some("Query"))?);
                }
                "cookie" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters
                        .push(parse_parameter_arg(&content, Some("Cookie"))?);
                }
                "response" => {
                    let content;
                    parenthesized!(content in input);
                    out.responses.push(parse_response_arg(&content)?);
                }
                "response_header" => {
                    let content;
                    parenthesized!(content in input);
                    out.response_headers
                        .push(parse_response_header_with_optional_status(
                            &content,
                            true,
                            "response_header(...)",
                        )?);
                }
                "error" => {
                    input.parse::<Token![=]>()?;
                    let ty: Type = input.parse()?;
                    out.errors.push(ty);
                }
                "errors" => {
                    let content;
                    parenthesized!(content in input);
                    let list = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
                    out.errors.extend(list);
                }
                other => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("unknown `#[openapi_middleware(...)]` argument `{other}`"),
                    ));
                }
            }

            if input.peek(Token![,]) {
                input.parse::<Token![,]>()?;
            }
        }

        Ok(out)
    }
}

fn parse_paren_or_eq_lit_str(input: ParseStream<'_>) -> syn::Result<String> {
    if input.peek(Token![=]) {
        input.parse::<Token![=]>()?;
        let lit: LitStr = input.parse()?;
        Ok(lit.value())
    } else {
        let content;
        parenthesized!(content in input);
        let lit: LitStr = content.parse()?;
        if !content.is_empty() {
            return Err(content.error("unexpected extra tokens inside scheme argument"));
        }
        Ok(lit.value())
    }
}

fn parse_security_scheme_arg(input: ParseStream<'_>) -> syn::Result<SecuritySchemeArg> {
    let mut name: Option<String> = None;
    let mut kind: Option<SecuritySchemeKind> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut bearer_format: Option<String> = None;

    let set_kind = |slot: &mut Option<SecuritySchemeKind>,
                    key: &Ident,
                    new_kind: SecuritySchemeKind|
     -> syn::Result<()> {
        if slot.is_some() {
            return Err(syn::Error::new_spanned(
                key,
                "`security_scheme(...)` may only specify one scheme type",
            ));
        }
        *slot = Some(new_kind);
        Ok(())
    };

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "name" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "summary" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                summary = Some(s.value());
            }
            "description" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "bearer_format" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                bearer_format = Some(s.value());
            }
            "bearer" => set_kind(&mut kind, &key, SecuritySchemeKind::Bearer)?,
            "bearer_jwt" => set_kind(&mut kind, &key, SecuritySchemeKind::BearerJwt)?,
            "basic" => set_kind(&mut kind, &key, SecuritySchemeKind::Basic)?,
            "mutual_tls" => set_kind(&mut kind, &key, SecuritySchemeKind::MutualTls)?,
            "http" => {
                let scheme = parse_paren_or_eq_lit_str(input)?;
                set_kind(&mut kind, &key, SecuritySchemeKind::Http(scheme))?;
            }
            "api_key_header" => {
                let header = parse_paren_or_eq_lit_str(input)?;
                set_kind(&mut kind, &key, SecuritySchemeKind::ApiKeyHeader(header))?;
            }
            "api_key_query" => {
                let param = parse_paren_or_eq_lit_str(input)?;
                set_kind(&mut kind, &key, SecuritySchemeKind::ApiKeyQuery(param))?;
            }
            "api_key_cookie" => {
                let cookie = parse_paren_or_eq_lit_str(input)?;
                set_kind(&mut kind, &key, SecuritySchemeKind::ApiKeyCookie(cookie))?;
            }
            "open_id_connect" => {
                let url = parse_paren_or_eq_lit_str(input)?;
                set_kind(&mut kind, &key, SecuritySchemeKind::OpenIdConnect(url))?;
            }
            "ref_path" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                set_kind(&mut kind, &key, SecuritySchemeKind::Ref(s.value()))?;
            }
            "component" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                set_kind(
                    &mut kind,
                    &key,
                    SecuritySchemeKind::Ref(format!("#/components/securitySchemes/{}", s.value())),
                )?;
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `security_scheme(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let name =
        name.ok_or_else(|| input.error("`security_scheme(...)` requires `name = \"...\"`"))?;
    let kind = kind.ok_or_else(|| {
        input.error(
            "`security_scheme(...)` requires a scheme type (e.g. `bearer`, `bearer_jwt`, `basic`, \
             `http(\"...\")`, `api_key_header(\"...\")`, `api_key_query(\"...\")`, \
             `api_key_cookie(\"...\")`, `open_id_connect(\"...\")`, `mutual_tls`, or `component = \"...\"`)",
        )
    })?;

    if bearer_format.is_some()
        && !matches!(
            kind,
            SecuritySchemeKind::Bearer | SecuritySchemeKind::Http(_)
        )
    {
        return Err(input.error(
            "`security_scheme(...)` only supports `bearer_format` with `bearer` or `http(...)`",
        ));
    }

    if summary.is_some() && !matches!(kind, SecuritySchemeKind::Ref(_)) {
        return Err(input.error(
            "`security_scheme(...)` only supports `summary` alongside `ref_path`/`component`",
        ));
    }

    Ok(SecuritySchemeArg {
        name,
        kind,
        summary,
        description,
        bearer_format,
    })
}

fn expand_security_scheme_stmt(arg: &SecuritySchemeArg) -> TokenStream {
    let name = &arg.name;
    let desc = arg.description.as_deref().unwrap_or("");
    let scheme_expr = match &arg.kind {
        SecuritySchemeKind::Bearer => {
            let set_fmt = arg
                .bearer_format
                .as_ref()
                .map(|f| quote!(.bearer_format(#f)));
            quote!(::laravel_rust_openapi_doc::SecurityScheme::bearer(#desc) #set_fmt)
        }
        SecuritySchemeKind::BearerJwt => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::bearer_jwt(#desc))
        }
        SecuritySchemeKind::Basic => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::basic(#desc))
        }
        SecuritySchemeKind::Http(scheme) => {
            let set_fmt = arg
                .bearer_format
                .as_ref()
                .map(|f| quote!(.bearer_format(#f)));
            quote!(::laravel_rust_openapi_doc::SecurityScheme::http(#scheme, #desc) #set_fmt)
        }
        SecuritySchemeKind::ApiKeyHeader(header) => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::api_key_header(#header, #desc))
        }
        SecuritySchemeKind::ApiKeyQuery(param) => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::api_key_query(#param, #desc))
        }
        SecuritySchemeKind::ApiKeyCookie(cookie) => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::api_key_cookie(#cookie, #desc))
        }
        SecuritySchemeKind::OpenIdConnect(url) => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::open_id_connect(#url, #desc))
        }
        SecuritySchemeKind::MutualTls => {
            quote!(::laravel_rust_openapi_doc::SecurityScheme::mutual_tls(#desc))
        }
        SecuritySchemeKind::Ref(ref_path) => {
            let set_summary = arg.summary.as_ref().map(|s| quote!(.summary(#s)));
            let set_desc = arg.description.as_ref().map(|d| quote!(.description(#d)));
            quote!(::laravel_rust_openapi_doc::spec::Reference::new(#ref_path) #set_summary #set_desc)
        }
    };

    quote! {
        ctx.security_scheme(#name, #scheme_expr);
    }
}

fn expand_inventory_submission(ty: &TokenStream) -> TokenStream {
    quote! {
        ::laravel_rust_openapi_doc::__private::inventory::submit! {
            ::laravel_rust_openapi_doc::middleware::MiddlewareDocEntry::for_type::<#ty>(|__mw| {
                #[allow(unused_imports)]
                use ::laravel_rust_openapi_doc::__private::{
                    FallbackRequestGuard as _, GuardInspectorProbe, InspectRequestGuard as _,
                };
                (&&GuardInspectorProbe::<#ty>(::core::marker::PhantomData)).inspect_guard(__mw)
            })
        }
    }
}

pub(crate) fn expand(args: TokenStream, item: &Item) -> syn::Result<TokenStream> {
    match item {
        Item::Impl(item_impl) => expand_impl(args, item_impl),
        Item::Struct(item_struct) => {
            if !item_struct.generics.params.is_empty()
                || item_struct.generics.where_clause.is_some()
            {
                return Err(syn::Error::new_spanned(
                    &item_struct.generics,
                    "`#[openapi_middleware(...)]` requires a non-generic type; for generic types, \
                     implement `OpenApiMiddleware` manually and register concrete types or a \
                     `MiddlewareDocEntry` pattern",
                ));
            }
            let ident = &item_struct.ident;
            expand_declarative(args, &quote!(#item_struct), &quote!(#ident))
        }
        Item::Enum(item_enum) => {
            if !item_enum.generics.params.is_empty() || item_enum.generics.where_clause.is_some() {
                return Err(syn::Error::new_spanned(
                    &item_enum.generics,
                    "`#[openapi_middleware(...)]` requires a non-generic type; for generic types, \
                     implement `OpenApiMiddleware` manually and register concrete types or a \
                     `MiddlewareDocEntry` pattern",
                ));
            }
            let ident = &item_enum.ident;
            expand_declarative(args, &quote!(#item_enum), &quote!(#ident))
        }
        other => Err(syn::Error::new_spanned(
            other,
            "`#[openapi_middleware]` can only be applied to a `struct`, `enum`, or \
             `impl OpenApiMiddleware for ...` block",
        )),
    }
}

fn expand_impl(args: TokenStream, item_impl: &ItemImpl) -> syn::Result<TokenStream> {
    if !args.is_empty() {
        return Err(syn::Error::new_spanned(
            args,
            "`#[openapi_middleware]` on an `impl` block takes no arguments",
        ));
    }
    if !item_impl.generics.params.is_empty() || item_impl.generics.where_clause.is_some() {
        return Err(syn::Error::new_spanned(
            &item_impl.generics,
            "`#[openapi_middleware]` on an `impl` block requires a concrete (non-generic) impl",
        ));
    }
    let Some((trait_path, _)) = &item_impl.trait_ else {
        return Err(syn::Error::new_spanned(
            item_impl,
            "`#[openapi_middleware]` on an `impl` block must be placed on `impl OpenApiMiddleware for ...`",
        ));
    };
    if trait_path
        .segments
        .last()
        .is_none_or(|seg| seg.ident != "OpenApiMiddleware")
    {
        return Err(syn::Error::new_spanned(
            trait_path,
            "`#[openapi_middleware]` on an `impl` block must implement `OpenApiMiddleware`",
        ));
    }

    let self_ty = &item_impl.self_ty;
    let ty_tokens = quote!(#self_ty);
    let submit = expand_inventory_submission(&ty_tokens);

    Ok(quote! {
        #item_impl
        #submit
    })
}

fn expand_declarative(
    args: TokenStream,
    item_tokens: &TokenStream,
    ty_tokens: &TokenStream,
) -> syn::Result<TokenStream> {
    let parsed: MiddlewareArgs = if args.is_empty() {
        MiddlewareArgs {
            security_schemes: Vec::new(),
            security: Vec::new(),
            unauthorized_response: None,
            parameters: Vec::new(),
            responses: Vec::new(),
            response_headers: Vec::new(),
            errors: Vec::new(),
        }
    } else {
        syn::parse2(args)?
    };

    let scheme_stmts: Vec<TokenStream> = parsed
        .security_schemes
        .iter()
        .map(expand_security_scheme_stmt)
        .collect();

    let security_stmts: Vec<TokenStream> = parsed
        .security
        .iter()
        .map(|req| quote!(ctx.security(#req);))
        .collect();

    let unauth_stmt = parsed
        .unauthorized_response
        .map(|enabled| quote!(ctx.unauthorized_response(#enabled);));

    let parameter_block = if parsed.parameters.is_empty() {
        TokenStream::new()
    } else {
        let stmts: Vec<TokenStream> = parsed
            .parameters
            .iter()
            .map(expand_parameter_stmt)
            .collect();
        quote! {
            {
                let __params = {
                    let registry = ctx.schemas();
                    let _ = &registry;
                    let mut __out = ::std::vec::Vec::new();
                    #(#stmts)*
                    __out
                };
                for __param in __params {
                    ctx.parameter(__param);
                }
            }
        }
    };

    let response_block = if parsed.responses.is_empty() {
        TokenStream::new()
    } else {
        let stmts: Vec<TokenStream> = parsed.responses.iter().map(expand_response_stmt).collect();
        quote! {
            {
                let __responses = {
                    let registry = ctx.schemas();
                    let _ = &registry;
                    let mut __out = ::std::vec::Vec::new();
                    #(#stmts)*
                    __out
                };
                for (__status, __resp) in __responses {
                    ctx.response(__status, __resp);
                }
            }
        }
    };

    let response_header_block = if parsed.response_headers.is_empty() {
        TokenStream::new()
    } else {
        let stmts: Vec<TokenStream> = parsed
            .response_headers
            .iter()
            .map(|(status, hdr)| {
                let name = &hdr.name;
                let value_expr = expand_response_header_value_expr(&hdr.kind);
                if let Some(status) = status {
                    quote! {
                        {
                            let __header = {
                                let registry = ctx.schemas();
                                let _ = &registry;
                                #value_expr
                            };
                            ctx.response_header(#status, #name, __header);
                        }
                    }
                } else {
                    quote! {
                        {
                            let __header = {
                                let registry = ctx.schemas();
                                let _ = &registry;
                                #value_expr
                            };
                            ctx.all_response_header(#name, __header);
                        }
                    }
                }
            })
            .collect();
        quote!(#(#stmts)*)
    };

    let error_stmts: Vec<TokenStream> = parsed
        .errors
        .iter()
        .map(|ty| quote!(ctx.errors::<#ty>();))
        .collect();

    let submit = expand_inventory_submission(ty_tokens);

    Ok(quote! {
        #item_tokens

        impl ::laravel_rust_openapi_doc::OpenApiMiddleware for #ty_tokens {
            fn describe_openapi(ctx: &mut ::laravel_rust_openapi_doc::MiddlewareDocContext<'_>) {
                let _ = &ctx;
                #(#scheme_stmts)*
                #(#security_stmts)*
                #unauth_stmt
                #parameter_block
                #response_block
                #response_header_block
                #(#error_stmts)*
            }
        }

        #submit
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_struct() -> Item {
        syn::parse_quote! {
            pub struct MyMiddleware;
        }
    }

    #[test]
    fn expands_declarative_middleware_with_all_options() {
        let item = unit_struct();
        let expanded = expand(
            quote! {
                security_scheme(name = "BearerAuth", bearer, description = "Runner token"),
                security_scheme(name = "RunnerId", api_key_header("X-Runner-Id"), description = "Runner ID"),
                security_scheme(name = "JwtAuth", bearer_jwt),
                security_scheme(name = "BasicAuth", basic),
                security_scheme(name = "DigestAuth", http("digest"), bearer_format = "custom"),
                security_scheme(name = "QueryKey", api_key_query("api_key")),
                security_scheme(name = "SessionCookie", api_key_cookie("laravel_session")),
                security_scheme(name = "OidcAuth", open_id_connect("https://auth.example.com/.well-known/openid-configuration")),
                security_scheme(name = "ClientCert", mutual_tls),
                security("BearerAuth+RunnerId"),
                header(name = "X-Tenant", required, description = "Tenant ID"),
                query(name = "trace", schema = bool),
                cookie(name = "pref"),
                parameter(name = "X-Custom", in = "header"),
                response(status = 403, description = "Tenant suspended"),
                response_header(name = "X-Trace-Id", description = "Trace identifier"),
                response_header(status = 429, name = "Retry-After", schema = u64),
                errors(MyError, OtherError),
            },
            &item,
        )
        .expect("valid middleware macro");

        let rendered = expanded.to_string();
        assert!(
            rendered
                .contains("impl :: laravel_rust_openapi_doc :: OpenApiMiddleware for MyMiddleware")
        );
        assert!(rendered.contains("security_scheme (\"BearerAuth\""));
        assert!(rendered.contains("api_key_header (\"X-Runner-Id\""));
        assert!(rendered.contains("bearer_jwt"));
        assert!(rendered.contains("SecurityScheme :: basic"));
        assert!(rendered.contains("SecurityScheme :: http (\"digest\""));
        assert!(rendered.contains("bearer_format (\"custom\")"));
        assert!(rendered.contains("api_key_query (\"api_key\""));
        assert!(rendered.contains("api_key_cookie (\"laravel_session\""));
        assert!(rendered.contains("open_id_connect"));
        assert!(rendered.contains("mutual_tls"));
        assert!(rendered.contains("ctx . security (\"BearerAuth+RunnerId\")"));
        assert!(rendered.contains("all_response_header (\"X-Trace-Id\""));
        assert!(rendered.contains("response_header (\"429\" , \"Retry-After\""));
        assert!(rendered.contains("ctx . errors :: < MyError > ()"));
        assert!(rendered.contains("ctx . errors :: < OtherError > ()"));
        assert!(rendered.contains("GuardInspectorProbe"));
    }

    #[test]
    fn preserves_singleton_and_inject_attributes_on_struct() {
        let item: Item = syn::parse_quote! {
            #[singleton]
            pub struct RunnerTokens {
                #[inject]
                db: Database,
            }
        };
        let expanded = expand(
            quote! {
                security_scheme(name = "RunnerAuth", bearer, description = "Runner token"),
                security("RunnerAuth"),
            },
            &item,
        )
        .expect("compatible with #[singleton]");
        let rendered = expanded.to_string();
        assert!(rendered.contains("# [singleton]"));
        assert!(rendered.contains("# [inject]"));
        assert!(rendered.contains("RunnerTokens"));
    }

    #[test]
    fn expands_manual_impl_block_registration() {
        let item: Item = syn::parse_quote! {
            impl OpenApiMiddleware for DynamicMiddleware {
                fn describe_openapi(ctx: &mut MiddlewareDocContext<'_>) {
                    let _ = ctx;
                }
            }
        };
        let expanded = expand(TokenStream::new(), &item).expect("valid impl registration");
        let rendered = expanded.to_string();
        assert!(rendered.contains("impl OpenApiMiddleware for DynamicMiddleware"));
        assert!(rendered.contains("MiddlewareDocEntry :: for_type :: < DynamicMiddleware >"));
    }

    #[test]
    fn rejects_invalid_middleware_arguments_and_items() {
        let item = unit_struct();
        assert!(
            expand(quote!(security_scheme(bearer)), &item)
                .unwrap_err()
                .to_string()
                .contains("requires `name = \"...\"`")
        );
        assert!(
            expand(quote!(security_scheme(name = "A")), &item)
                .unwrap_err()
                .to_string()
                .contains("requires a scheme type")
        );
        assert!(
            expand(
                quote!(security_scheme(name = "A", basic, bearer_format = "JWT")),
                &item
            )
            .unwrap_err()
            .to_string()
            .contains("only supports `bearer_format`")
        );
        assert!(
            expand(quote!(bogus = "x"), &item)
                .unwrap_err()
                .to_string()
                .contains("unknown `#[openapi_middleware(...)]` argument `bogus`")
        );

        let generic_struct: Item = syn::parse_quote! {
            pub struct GenericMw<T>(T);
        };
        assert!(
            expand(
                quote!(response(status = 400, description = "Bad")),
                &generic_struct
            )
            .unwrap_err()
            .to_string()
            .contains("requires a non-generic type")
        );

        let impl_with_args: Item = syn::parse_quote! {
            impl OpenApiMiddleware for MyMiddleware {
                fn describe_openapi(_ctx: &mut MiddlewareDocContext<'_>) {}
            }
        };
        assert!(
            expand(quote!(security("A")), &impl_with_args)
                .unwrap_err()
                .to_string()
                .contains("takes no arguments")
        );
    }
}
