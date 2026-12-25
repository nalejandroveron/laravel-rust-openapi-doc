//! Expansion for the `#[openapi(...)]` attribute macro on Laravel handler functions.

use proc_macro2::TokenStream;
use quote::quote;
use syn::ext::IdentExt;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, ItemFn, LitBool, LitInt, LitStr, Token, Type, parenthesized};

use crate::attrs::{
    ExternalDocsAttr, extract_doc_comment, parse_extension_stream, parse_external_docs_stream,
    parse_json_value_expr, split_doc_summary_description,
};
use crate::schema_derive::expand_external_docs_expr;

struct OpenApiArgs {
    operation_id: Option<String>,
    summary: Option<String>,
    description: Option<String>,
    external_docs: Option<ExternalDocsAttr>,
    tags: Vec<String>,
    deprecated: bool,
    public: bool,
    security: Vec<String>,
    parameters: Vec<ParameterArg>,
    request_body: Option<RequestBodyArg>,
    responses: Vec<ResponseArg>,
    errors: Vec<Type>,
    callbacks: Vec<CallbackArg>,
    extensions: Vec<(String, TokenStream)>,
}

pub(crate) struct ExampleArg {
    name: String,
    summary: Option<String>,
    description: Option<String>,
    kind: ExampleKind,
}

enum ExampleKind {
    Value(TokenStream),
    ExternalValue(String),
    Ref(String),
}

pub(crate) enum ParameterArg {
    Ref {
        ref_path: String,
        summary: Option<String>,
        description: Option<String>,
    },
    Inline {
        name: String,
        /// Variant name on `ParameterLocation` ("Path", "Query", "Header", "Cookie").
        location: &'static str,
        description: Option<String>,
        required: Option<bool>,
        deprecated: Option<bool>,
        allow_empty_value: Option<bool>,
        /// Variant name on `ParameterStyle`.
        style: Option<&'static str>,
        explode: Option<bool>,
        allow_reserved: Option<bool>,
        schema: Option<Box<Type>>,
        content_type: Option<String>,
        example: Option<TokenStream>,
        examples: Vec<ExampleArg>,
    },
}

enum RequestBodyArg {
    Ref {
        ref_path: String,
        summary: Option<String>,
        description: Option<String>,
    },
    Inline {
        description: Option<String>,
        required: Option<bool>,
        body: Option<Box<Type>>,
        content_type: Option<String>,
        example: Option<TokenStream>,
        examples: Vec<ExampleArg>,
        contents: Vec<ResponseContentArg>,
    },
}

pub(crate) enum ResponseArg {
    Ref {
        status: String,
        ref_path: String,
        summary: Option<String>,
        description: Option<String>,
    },
    Inline {
        status: String,
        description: String,
        contents: Vec<ResponseContentArg>,
        headers: Vec<ResponseHeaderArg>,
        links: Vec<ResponseLinkArg>,
    },
}

pub(crate) struct ResponseContentArg {
    media_type: String,
    body: Option<Box<Type>>,
    example: Option<TokenStream>,
    examples: Vec<ExampleArg>,
}

pub(crate) enum ResponseHeaderKind {
    Ref {
        ref_path: String,
        summary: Option<String>,
        description: Option<String>,
    },
    Inline {
        description: Option<String>,
        schema: Option<Box<Type>>,
        content_type: Option<String>,
        style: Option<&'static str>,
        explode: Option<bool>,
        required: Option<bool>,
        deprecated: Option<bool>,
        example: Option<TokenStream>,
        examples: Vec<ExampleArg>,
    },
}

pub(crate) struct ResponseHeaderArg {
    pub(crate) name: String,
    pub(crate) kind: ResponseHeaderKind,
}

enum ResponseLinkKind {
    Ref {
        ref_path: String,
        summary: Option<String>,
        description: Option<String>,
    },
    Inline {
        operation_id: Option<String>,
        operation_ref: Option<String>,
        parameters: Vec<(String, TokenStream)>,
        request_body: Option<TokenStream>,
        description: Option<String>,
        server: Option<String>,
    },
}

pub(crate) struct ResponseLinkArg {
    name: String,
    kind: ResponseLinkKind,
}

struct CallbackArg {
    name: String,
    kind: CallbackKind,
    summary: Option<String>,
    description: Option<String>,
}

enum CallbackKind {
    Ref {
        ref_path: String,
    },
    Inline {
        expression: String,
        method: String,
        operation_id: Option<String>,
        body: Option<Box<Type>>,
        response_status: String,
        response_description: String,
        response_body: Option<Box<Type>>,
    },
}

impl Parse for OpenApiArgs {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut out = Self {
            operation_id: None,
            summary: None,
            description: None,
            external_docs: None,
            tags: Vec::new(),
            deprecated: false,
            public: false,
            security: Vec::new(),
            parameters: Vec::new(),
            request_body: None,
            responses: Vec::new(),
            errors: Vec::new(),
            callbacks: Vec::new(),
            extensions: Vec::new(),
        };

        while !input.is_empty() {
            let key: Ident = input.parse()?;
            match key.to_string().as_str() {
                "operation_id" => {
                    input.parse::<Token![=]>()?;
                    let lit: LitStr = input.parse()?;
                    out.operation_id = Some(lit.value());
                }
                "summary" => {
                    input.parse::<Token![=]>()?;
                    let lit: LitStr = input.parse()?;
                    out.summary = Some(lit.value());
                }
                "description" => {
                    input.parse::<Token![=]>()?;
                    let lit: LitStr = input.parse()?;
                    out.description = Some(lit.value());
                }
                "external_docs" => {
                    let content;
                    parenthesized!(content in input);
                    out.external_docs = Some(parse_external_docs_stream(&content)?);
                }
                "extension" => {
                    let content;
                    parenthesized!(content in input);
                    out.extensions.push(parse_extension_stream(&content)?);
                }
                "tag" => {
                    input.parse::<Token![=]>()?;
                    let lit: LitStr = input.parse()?;
                    out.tags.push(lit.value());
                }
                "tags" => {
                    let content;
                    parenthesized!(content in input);
                    let list = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                    out.tags.extend(list.into_iter().map(|s| s.value()));
                }
                "deprecated" => {
                    out.deprecated = true;
                }
                "public" => {
                    out.public = true;
                }
                "security" => {
                    let content;
                    parenthesized!(content in input);
                    let list = Punctuated::<LitStr, Token![,]>::parse_terminated(&content)?;
                    out.security.extend(list.into_iter().map(|s| s.value()));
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
                "cookie" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters
                        .push(parse_parameter_arg(&content, Some("Cookie"))?);
                }
                "query" => {
                    let content;
                    parenthesized!(content in input);
                    out.parameters
                        .push(parse_parameter_arg(&content, Some("Query"))?);
                }
                "request_body" => {
                    if out.request_body.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "duplicate `request_body(...)` in `#[openapi(...)]`",
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    out.request_body = Some(parse_request_body_arg(&content)?);
                }
                "response" => {
                    let content;
                    parenthesized!(content in input);
                    out.responses.push(parse_response_arg(&content)?);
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
                "callback" => {
                    let content;
                    parenthesized!(content in input);
                    out.callbacks.push(parse_callback_arg(&content)?);
                }
                other => {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("unknown `#[openapi(...)]` argument `{other}`"),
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

pub(crate) fn parse_bool_flag_or_kv(input: ParseStream<'_>) -> syn::Result<bool> {
    if input.peek(Token![=]) {
        input.parse::<Token![=]>()?;
        let lit: LitBool = input.parse()?;
        Ok(lit.value)
    } else {
        Ok(true)
    }
}

fn parse_parameter_location(lit: &LitStr) -> syn::Result<&'static str> {
    match lit.value().to_ascii_lowercase().as_str() {
        "path" => Ok("Path"),
        "query" => Ok("Query"),
        "header" => Ok("Header"),
        "cookie" => Ok("Cookie"),
        other => Err(syn::Error::new_spanned(
            lit,
            format!(
                "unsupported parameter location `{other}` (expected one of query, header, cookie, path)"
            ),
        )),
    }
}

fn parse_parameter_style(lit: &LitStr) -> syn::Result<&'static str> {
    match lit.value().as_str() {
        "matrix" => Ok("Matrix"),
        "label" => Ok("Label"),
        "form" => Ok("Form"),
        "simple" => Ok("Simple"),
        "spaceDelimited" | "space_delimited" => Ok("SpaceDelimited"),
        "pipeDelimited" | "pipe_delimited" => Ok("PipeDelimited"),
        "deepObject" | "deep_object" => Ok("DeepObject"),
        other => Err(syn::Error::new_spanned(
            lit,
            format!(
                "unsupported parameter style `{other}` (expected one of matrix, label, form, simple, spaceDelimited, pipeDelimited, deepObject)"
            ),
        )),
    }
}

fn parse_example_arg(input: ParseStream<'_>) -> syn::Result<ExampleArg> {
    let mut name: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut value: Option<TokenStream> = None;
    let mut external_value: Option<String> = None;
    let mut ref_path: Option<String> = None;

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        input.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "name" => {
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "summary" => {
                let s: LitStr = input.parse()?;
                summary = Some(s.value());
            }
            "description" => {
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "value" => {
                value = Some(parse_json_value_expr(input)?);
            }
            "external_value" => {
                let s: LitStr = input.parse()?;
                external_value = Some(s.value());
            }
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`example(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`example(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/examples/{}", s.value()));
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `example(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let name = name.ok_or_else(|| input.error("`example(...)` requires `name = \"...\"`"))?;
    let kind = match (ref_path, value, external_value) {
        (Some(ref_path), None, None) => ExampleKind::Ref(ref_path),
        (Some(_), _, _) => {
            return Err(input.error(
                "`example(...)` cannot combine `ref_path`/`component` with `value` or `external_value`",
            ));
        }
        (None, Some(_), Some(_)) => {
            return Err(input.error("`example(...)` cannot combine `value` and `external_value`"));
        }
        (None, Some(v), None) => ExampleKind::Value(v),
        (None, None, Some(ext)) => ExampleKind::ExternalValue(ext),
        (None, None, None) => {
            return Err(input.error(
                "`example(...)` requires one of `value = ...`, `external_value = \"...\"`, `ref_path = \"...\"`, or `component = \"...\"`",
            ));
        }
    };

    Ok(ExampleArg {
        name,
        summary,
        description,
        kind,
    })
}

pub(crate) fn parse_parameter_arg(
    input: ParseStream<'_>,
    preset_location: Option<&'static str>,
) -> syn::Result<ParameterArg> {
    let mut ref_path: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut name: Option<String> = None;
    let mut location: Option<&'static str> = preset_location;
    let mut description: Option<String> = None;
    let mut required: Option<bool> = None;
    let mut deprecated: Option<bool> = None;
    let mut allow_empty_value: Option<bool> = None;
    let mut style: Option<&'static str> = None;
    let mut explode: Option<bool> = None;
    let mut allow_reserved: Option<bool> = None;
    let mut schema: Option<Box<Type>> = None;
    let mut content_type: Option<String> = None;
    let mut example: Option<TokenStream> = None;
    let mut examples: Vec<ExampleArg> = Vec::new();

    let macro_label = match preset_location {
        Some("Header") => "header",
        Some("Cookie") => "cookie",
        Some("Query") => "query",
        _ => "parameter",
    };

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!(
                            "`{macro_label}(...)` cannot specify both `ref_path` and `component`"
                        ),
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!(
                            "`{macro_label}(...)` cannot specify both `ref_path` and `component`"
                        ),
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/parameters/{}", s.value()));
            }
            "summary" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                summary = Some(s.value());
            }
            "name" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "in" | "location" => {
                if preset_location.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!(
                            "`{macro_label}(...)` already implies `in = \"{macro_label}\"`; omit `in`/`location`"
                        ),
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                location = Some(parse_parameter_location(&s)?);
            }
            "description" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "required" => {
                required = Some(parse_bool_flag_or_kv(input)?);
            }
            "deprecated" => {
                deprecated = Some(parse_bool_flag_or_kv(input)?);
            }
            "allow_empty_value" => {
                allow_empty_value = Some(parse_bool_flag_or_kv(input)?);
            }
            "style" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                style = Some(parse_parameter_style(&s)?);
            }
            "explode" => {
                explode = Some(parse_bool_flag_or_kv(input)?);
            }
            "allow_reserved" => {
                allow_reserved = Some(parse_bool_flag_or_kv(input)?);
            }
            "schema" => {
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                schema = Some(Box::new(ty));
            }
            "content_type" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                content_type = Some(s.value());
            }
            "example" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if !examples.is_empty() {
                        return Err(syn::Error::new_spanned(
                            key,
                            format!(
                                "`{macro_label}(...)` cannot specify both `example = ...` and named `example(...)` entries"
                            ),
                        ));
                    }
                    example = Some(parse_json_value_expr(input)?);
                } else {
                    if example.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            format!(
                                "`{macro_label}(...)` cannot specify both `example = ...` and named `example(...)` entries"
                            ),
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    examples.push(parse_example_arg(&content)?);
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `{macro_label}(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    if let Some(ref_path) = ref_path {
        if name.is_some()
            || (preset_location.is_none() && location.is_some())
            || required.is_some()
            || deprecated.is_some()
            || allow_empty_value.is_some()
            || style.is_some()
            || explode.is_some()
            || allow_reserved.is_some()
            || schema.is_some()
            || content_type.is_some()
            || example.is_some()
            || !examples.is_empty()
        {
            return Err(input.error(format!(
                "`{macro_label}(...)` with `ref_path`/`component` may only specify sibling `summary` and `description`"
            )));
        }
        return Ok(ParameterArg::Ref {
            ref_path,
            summary,
            description,
        });
    }

    if summary.is_some() {
        return Err(input.error(format!(
            "`{macro_label}(...)` only supports `summary` alongside `ref_path`/`component`"
        )));
    }

    let name =
        name.ok_or_else(|| input.error(format!("`{macro_label}(...)` requires `name = \"...\"`")))?;
    let location = location.ok_or_else(|| {
        input.error(
            "`parameter(...)` requires `in = \"query\" | \"header\" | \"cookie\" | \"path\"`",
        )
    })?;

    if content_type.is_some() && (style.is_some() || explode.is_some() || allow_reserved.is_some())
    {
        return Err(input.error(format!(
            "`{macro_label}(...)` cannot combine `content_type` with `style`, `explode`, or `allow_reserved`"
        )));
    }

    Ok(ParameterArg::Inline {
        name,
        location,
        description,
        required,
        deprecated,
        allow_empty_value,
        style,
        explode,
        allow_reserved,
        schema,
        content_type,
        example,
        examples,
    })
}

fn parse_response_content_arg(
    input: ParseStream<'_>,
    parent_label: &str,
) -> syn::Result<ResponseContentArg> {
    let mut media_type: Option<String> = None;
    let mut body: Option<Box<Type>> = None;
    let mut example: Option<TokenStream> = None;
    let mut examples: Vec<ExampleArg> = Vec::new();

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "content_type" | "media_type" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                media_type = Some(s.value());
            }
            "body" | "schema" => {
                if body.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`content(...)` cannot specify both `body` and `schema`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                body = Some(Box::new(ty));
            }
            "example" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if !examples.is_empty() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`content(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    example = Some(parse_json_value_expr(input)?);
                } else {
                    if example.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`content(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    examples.push(parse_example_arg(&content)?);
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `{parent_label}(content(...))` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let media_type = media_type.ok_or_else(|| {
        input.error(format!(
            "`{parent_label}(content(...))` requires `content_type = \"...\"`"
        ))
    })?;

    Ok(ResponseContentArg {
        media_type,
        body,
        example,
        examples,
    })
}

fn parse_response_header_arg(input: ParseStream<'_>) -> syn::Result<ResponseHeaderArg> {
    let (_, header) =
        parse_response_header_with_optional_status(input, false, "response(header(...))")?;
    Ok(header)
}

pub(crate) fn parse_response_header_with_optional_status(
    input: ParseStream<'_>,
    allow_status: bool,
    label: &str,
) -> syn::Result<(Option<String>, ResponseHeaderArg)> {
    let mut status: Option<String> = None;
    let mut name: Option<String> = None;
    let mut ref_path: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut schema: Option<Box<Type>> = None;
    let mut content_type: Option<String> = None;
    let mut style: Option<&'static str> = None;
    let mut explode: Option<bool> = None;
    let mut required: Option<bool> = None;
    let mut deprecated: Option<bool> = None;
    let mut example: Option<TokenStream> = None;
    let mut examples: Vec<ExampleArg> = Vec::new();

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "status" if allow_status => {
                input.parse::<Token![=]>()?;
                if input.peek(LitInt) {
                    let code: LitInt = input.parse()?;
                    status = Some(code.base10_digits().to_owned());
                } else {
                    let s: LitStr = input.parse()?;
                    status = Some(s.value());
                }
            }
            "name" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("`{label}` cannot specify both `ref_path` and `component`"),
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        format!("`{label}` cannot specify both `ref_path` and `component`"),
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/headers/{}", s.value()));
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
            "schema" => {
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                schema = Some(Box::new(ty));
            }
            "content_type" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                content_type = Some(s.value());
            }
            "style" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                style = Some(parse_parameter_style(&s)?);
            }
            "explode" => {
                explode = Some(parse_bool_flag_or_kv(input)?);
            }
            "required" => {
                required = Some(parse_bool_flag_or_kv(input)?);
            }
            "deprecated" => {
                deprecated = Some(parse_bool_flag_or_kv(input)?);
            }
            "example" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if !examples.is_empty() {
                        return Err(syn::Error::new_spanned(
                            key,
                            format!(
                                "`{label}` cannot specify both `example = ...` and named `example(...)` entries"
                            ),
                        ));
                    }
                    example = Some(parse_json_value_expr(input)?);
                } else {
                    if example.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            format!(
                                "`{label}` cannot specify both `example = ...` and named `example(...)` entries"
                            ),
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    examples.push(parse_example_arg(&content)?);
                }
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `{label}` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let name = name.ok_or_else(|| input.error(format!("`{label}` requires `name = \"...\"`")))?;

    if let Some(ref_path) = ref_path {
        if schema.is_some()
            || content_type.is_some()
            || style.is_some()
            || explode.is_some()
            || required.is_some()
            || deprecated.is_some()
            || example.is_some()
            || !examples.is_empty()
        {
            return Err(input.error(format!(
                "`{label}` with `ref_path`/`component` may only specify sibling `summary` and `description`"
            )));
        }
        return Ok((
            status,
            ResponseHeaderArg {
                name,
                kind: ResponseHeaderKind::Ref {
                    ref_path,
                    summary,
                    description,
                },
            },
        ));
    }

    if content_type.is_some() && (style.is_some() || explode.is_some()) {
        return Err(input.error(format!(
            "`{label}` cannot combine `content_type` with `style` or `explode`"
        )));
    }

    Ok((
        status,
        ResponseHeaderArg {
            name,
            kind: ResponseHeaderKind::Inline {
                description,
                schema,
                content_type,
                style,
                explode,
                required,
                deprecated,
                example,
                examples,
            },
        },
    ))
}

fn parse_response_link_arg(input: ParseStream<'_>) -> syn::Result<ResponseLinkArg> {
    let mut name: Option<String> = None;
    let mut ref_path: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut operation_id: Option<String> = None;
    let mut operation_ref: Option<String> = None;
    let mut parameters: Vec<(String, TokenStream)> = Vec::new();
    let mut request_body: Option<TokenStream> = None;
    let mut description: Option<String> = None;
    let mut server: Option<String> = None;

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "name" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`response(link(...))` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`response(link(...))` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/links/{}", s.value()));
            }
            "summary" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                summary = Some(s.value());
            }
            "operation_id" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                operation_id = Some(s.value());
            }
            "operation_ref" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                operation_ref = Some(s.value());
            }
            "parameter" => {
                let inner;
                parenthesized!(inner in input);
                let mut p_name: Option<String> = None;
                let mut p_val: Option<TokenStream> = None;
                while !inner.is_empty() {
                    let pk: Ident = inner.call(Ident::parse_any)?;
                    inner.parse::<Token![=]>()?;
                    match pk.to_string().as_str() {
                        "name" => {
                            let s: LitStr = inner.parse()?;
                            p_name = Some(s.value());
                        }
                        "value" => {
                            p_val = Some(parse_json_value_expr(&inner)?);
                        }
                        other => {
                            return Err(syn::Error::new_spanned(
                                pk,
                                format!("unknown `link(parameter(...))` field `{other}`"),
                            ));
                        }
                    }
                    if inner.peek(Token![,]) {
                        inner.parse::<Token![,]>()?;
                    }
                }
                let p_name = p_name.ok_or_else(|| {
                    inner.error("`link(parameter(...))` requires `name = \"...\"`")
                })?;
                let p_val = p_val
                    .ok_or_else(|| inner.error("`link(parameter(...))` requires `value = ...`"))?;
                parameters.push((p_name, p_val));
            }
            "request_body" => {
                input.parse::<Token![=]>()?;
                request_body = Some(parse_json_value_expr(input)?);
            }
            "description" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "server" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                server = Some(s.value());
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `response(link(...))` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let name =
        name.ok_or_else(|| input.error("`response(link(...))` requires `name = \"...\"`"))?;

    if let Some(ref_path) = ref_path {
        if operation_id.is_some()
            || operation_ref.is_some()
            || !parameters.is_empty()
            || request_body.is_some()
            || server.is_some()
        {
            return Err(input.error(
                "`response(link(...))` with `ref_path`/`component` may only specify sibling `summary` and `description`",
            ));
        }
        return Ok(ResponseLinkArg {
            name,
            kind: ResponseLinkKind::Ref {
                ref_path,
                summary,
                description,
            },
        });
    }

    if operation_id.is_some() && operation_ref.is_some() {
        return Err(input.error(
            "`response(link(...))` cannot specify both `operation_id` and `operation_ref`",
        ));
    }
    if operation_id.is_none() && operation_ref.is_none() {
        return Err(input.error(
            "`response(link(...))` requires `operation_id = \"...\"`, `operation_ref = \"...\"`, `component = \"...\"`, or `ref_path = \"...\"`",
        ));
    }

    Ok(ResponseLinkArg {
        name,
        kind: ResponseLinkKind::Inline {
            operation_id,
            operation_ref,
            parameters,
            request_body,
            description,
            server,
        },
    })
}

fn parse_request_body_arg(input: ParseStream<'_>) -> syn::Result<RequestBodyArg> {
    let mut ref_path: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut required: Option<bool> = None;
    let mut body: Option<Box<Type>> = None;
    let mut content_type: Option<String> = None;
    let mut example: Option<TokenStream> = None;
    let mut examples: Vec<ExampleArg> = Vec::new();
    let mut explicit_contents: Vec<ResponseContentArg> = Vec::new();

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`request_body(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`request_body(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/requestBodies/{}", s.value()));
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
            "required" => {
                required = Some(parse_bool_flag_or_kv(input)?);
            }
            "body" | "schema" => {
                if body.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`request_body(...)` cannot specify both `body` and `schema`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                body = Some(Box::new(ty));
            }
            "content_type" | "media_type" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                content_type = Some(s.value());
            }
            "example" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if !examples.is_empty() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`request_body(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    example = Some(parse_json_value_expr(input)?);
                } else {
                    if example.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`request_body(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    examples.push(parse_example_arg(&content)?);
                }
            }
            "content" => {
                let content;
                parenthesized!(content in input);
                explicit_contents.push(parse_response_content_arg(&content, "request_body")?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `request_body(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let has_inline_content =
        body.is_some() || content_type.is_some() || example.is_some() || !examples.is_empty();

    if let Some(ref_path) = ref_path {
        if required.is_some() || !explicit_contents.is_empty() || has_inline_content {
            return Err(input.error(
                "`request_body(...)` with `ref_path`/`component` may only specify sibling `summary` and `description`",
            ));
        }
        return Ok(RequestBodyArg::Ref {
            ref_path,
            summary,
            description,
        });
    }

    if !explicit_contents.is_empty() && has_inline_content {
        return Err(input.error(
            "`request_body(...)` cannot combine `content(...)` with top-level `body`, `content_type`, or `example`",
        ));
    }

    if description.is_none()
        && required.is_none()
        && explicit_contents.is_empty()
        && !has_inline_content
    {
        return Err(input.error(
            "`request_body(...)` requires at least one field (`description`, `required`, `body`, `content_type`, `content(...)`, `example`, `component`, or `ref_path`)",
        ));
    }

    Ok(RequestBodyArg::Inline {
        description,
        required,
        body,
        content_type,
        example,
        examples,
        contents: explicit_contents,
    })
}

pub(crate) fn parse_response_arg(input: ParseStream<'_>) -> syn::Result<ResponseArg> {
    let mut status: Option<String> = None;
    let mut ref_path: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut body: Option<Box<Type>> = None;
    let mut content_type: Option<String> = None;
    let mut example: Option<TokenStream> = None;
    let mut examples: Vec<ExampleArg> = Vec::new();
    let mut explicit_contents: Vec<ResponseContentArg> = Vec::new();
    let mut headers: Vec<ResponseHeaderArg> = Vec::new();
    let mut links: Vec<ResponseLinkArg> = Vec::new();

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "status" => {
                input.parse::<Token![=]>()?;
                if input.peek(LitInt) {
                    let code: LitInt = input.parse()?;
                    status = Some(code.base10_digits().to_owned());
                } else {
                    let s: LitStr = input.parse()?;
                    status = Some(s.value());
                }
            }
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`response(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`response(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/responses/{}", s.value()));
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
            "body" => {
                input.parse::<Token![=]>()?;
                let ty: Type = input.parse()?;
                body = Some(Box::new(ty));
            }
            "content_type" | "media_type" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                content_type = Some(s.value());
            }
            "example" => {
                if input.peek(Token![=]) {
                    input.parse::<Token![=]>()?;
                    if !examples.is_empty() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`response(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    example = Some(parse_json_value_expr(input)?);
                } else {
                    if example.is_some() {
                        return Err(syn::Error::new_spanned(
                            key,
                            "`response(...)` cannot specify both `example = ...` and named `example(...)` entries",
                        ));
                    }
                    let content;
                    parenthesized!(content in input);
                    examples.push(parse_example_arg(&content)?);
                }
            }
            "content" => {
                let content;
                parenthesized!(content in input);
                explicit_contents.push(parse_response_content_arg(&content, "response")?);
            }
            "header" => {
                let content;
                parenthesized!(content in input);
                headers.push(parse_response_header_arg(&content)?);
            }
            "link" => {
                let content;
                parenthesized!(content in input);
                links.push(parse_response_link_arg(&content)?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `response(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let status = status.ok_or_else(|| input.error("`response(...)` requires `status = ...`"))?;
    let has_inline_content =
        body.is_some() || content_type.is_some() || example.is_some() || !examples.is_empty();

    if let Some(ref_path) = ref_path {
        if !explicit_contents.is_empty()
            || has_inline_content
            || !headers.is_empty()
            || !links.is_empty()
        {
            return Err(input.error(
                "`response(...)` with `ref_path`/`component` may only specify sibling `summary` and `description`",
            ));
        }
        return Ok(ResponseArg::Ref {
            status,
            ref_path,
            summary,
            description,
        });
    }

    let description = description.unwrap_or_else(|| "Response".to_owned());

    if !explicit_contents.is_empty() && has_inline_content {
        return Err(input.error(
            "`response(...)` cannot combine `content(...)` with top-level `body`, `content_type`, or `example`",
        ));
    }

    let contents = if !explicit_contents.is_empty() {
        explicit_contents
    } else if body.is_some() || content_type.is_some() {
        vec![ResponseContentArg {
            media_type: content_type.unwrap_or_else(|| "application/json".to_owned()),
            body,
            example,
            examples,
        }]
    } else if example.is_some() || !examples.is_empty() {
        return Err(input.error(
            "`response(...)` with `example` requires `body = ...` or `content_type = \"...\"`",
        ));
    } else {
        Vec::new()
    };

    Ok(ResponseArg::Inline {
        status,
        description,
        contents,
        headers,
        links,
    })
}

fn parse_callback_arg(input: ParseStream<'_>) -> syn::Result<CallbackArg> {
    let mut name: Option<String> = None;
    let mut expression: Option<String> = None;
    let mut ref_path: Option<String> = None;
    let mut method: Option<String> = None;
    let mut operation_id: Option<String> = None;
    let mut summary: Option<String> = None;
    let mut description: Option<String> = None;
    let mut body: Option<Box<Type>> = None;
    let mut response_status: Option<String> = None;
    let mut response_description: Option<String> = None;
    let mut response_body: Option<Box<Type>> = None;

    while !input.is_empty() {
        let key: Ident = input.parse()?;
        input.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "name" => {
                let s: LitStr = input.parse()?;
                name = Some(s.value());
            }
            "expression" => {
                let s: LitStr = input.parse()?;
                expression = Some(s.value());
            }
            "ref_path" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`callback(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                let s: LitStr = input.parse()?;
                ref_path = Some(s.value());
            }
            "component" => {
                if ref_path.is_some() {
                    return Err(syn::Error::new_spanned(
                        key,
                        "`callback(...)` cannot specify both `ref_path` and `component`",
                    ));
                }
                let s: LitStr = input.parse()?;
                ref_path = Some(format!("#/components/callbacks/{}", s.value()));
            }
            "method" => {
                let s: LitStr = input.parse()?;
                let normalized = s.value().to_ascii_lowercase();
                if !matches!(
                    normalized.as_str(),
                    "get" | "post" | "put" | "patch" | "delete" | "options" | "head" | "trace"
                ) {
                    return Err(syn::Error::new_spanned(
                        s,
                        format!(
                            "unsupported callback HTTP method `{normalized}` (expected one of get, post, put, patch, delete, options, head, trace)"
                        ),
                    ));
                }
                method = Some(normalized);
            }
            "operation_id" => {
                let s: LitStr = input.parse()?;
                operation_id = Some(s.value());
            }
            "summary" => {
                let s: LitStr = input.parse()?;
                summary = Some(s.value());
            }
            "description" => {
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "body" => {
                let ty: Type = input.parse()?;
                body = Some(Box::new(ty));
            }
            "response_status" => {
                if input.peek(LitInt) {
                    let code: LitInt = input.parse()?;
                    response_status = Some(code.base10_digits().to_owned());
                } else {
                    let s: LitStr = input.parse()?;
                    response_status = Some(s.value());
                }
            }
            "response_description" => {
                let s: LitStr = input.parse()?;
                response_description = Some(s.value());
            }
            "response_body" => {
                let ty: Type = input.parse()?;
                response_body = Some(Box::new(ty));
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!("unknown `callback(...)` field `{other}`"),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let name = name.ok_or_else(|| input.error("`callback(...)` requires `name = \"...\"`"))?;

    let kind = match (ref_path, expression) {
        (Some(_), Some(_)) => {
            return Err(input
                .error("`callback(...)` cannot combine `ref_path`/`component` with `expression`"));
        }
        (Some(ref_path), None) => {
            if method.is_some()
                || operation_id.is_some()
                || body.is_some()
                || response_status.is_some()
                || response_description.is_some()
                || response_body.is_some()
            {
                return Err(input.error(
                    "`callback(...)` with `ref_path`/`component` cannot also specify `method`, `operation_id`, `body`, or `response_*`",
                ));
            }
            CallbackKind::Ref { ref_path }
        }
        (None, Some(expression)) => CallbackKind::Inline {
            expression,
            method: method.unwrap_or_else(|| "post".to_owned()),
            operation_id,
            body,
            response_status: response_status.unwrap_or_else(|| "200".to_owned()),
            response_description: response_description
                .unwrap_or_else(|| "Callback received".to_owned()),
            response_body,
        },
        (None, None) => {
            return Err(input.error(
                "`callback(...)` requires either `expression = \"...\"` or `ref_path = \"...\"` / `component = \"...\"`",
            ));
        }
    };

    Ok(CallbackArg {
        name,
        kind,
        summary,
        description,
    })
}

pub(crate) fn expand(args: TokenStream, func: &ItemFn) -> syn::Result<TokenStream> {
    let parsed: OpenApiArgs = if args.is_empty() {
        OpenApiArgs {
            operation_id: None,
            summary: None,
            description: None,
            external_docs: None,
            tags: Vec::new(),
            deprecated: false,
            public: false,
            security: Vec::new(),
            parameters: Vec::new(),
            request_body: None,
            responses: Vec::new(),
            errors: Vec::new(),
            callbacks: Vec::new(),
            extensions: Vec::new(),
        }
    } else {
        syn::parse2(args)?
    };

    if !func.sig.generics.params.is_empty() {
        return Err(syn::Error::new_spanned(
            &func.sig.generics,
            "`#[openapi]` cannot be placed on generic handler functions",
        ));
    }

    let (doc_summary, doc_description) = extract_doc_comment(&func.attrs)
        .map_or((None, None), |d| split_doc_summary_description(&d));

    let summary = parsed.summary.or(doc_summary);
    let description = parsed.description.or(doc_description);

    let fn_ident = &func.sig.ident;

    let op_id_expr = option_str(parsed.operation_id.as_deref());
    let summary_expr = option_str(summary.as_deref());
    let description_expr = option_str(description.as_deref());
    let tags = &parsed.tags;
    let deprecated = parsed.deprecated;
    let public = parsed.public;
    let security = &parsed.security;

    let parameter_stmts: Vec<TokenStream> = parsed
        .parameters
        .iter()
        .map(expand_parameter_stmt)
        .collect();

    let request_body_stmt = parsed.request_body.as_ref().map(expand_request_body_stmt);

    let response_stmts: Vec<TokenStream> =
        parsed.responses.iter().map(expand_response_stmt).collect();

    let error_stmts: Vec<TokenStream> = parsed
        .errors
        .iter()
        .map(|ty| {
            quote! {
                __out.extend(<#ty as ::laravel_rust_openapi_doc::OpenApiErrors>::openapi_errors());
            }
        })
        .collect();

    let external_docs_body = if let Some(docs) = &parsed.external_docs {
        let expr = expand_external_docs_expr(docs);
        quote!(::core::option::Option::Some(#expr))
    } else {
        quote!(::core::option::Option::None)
    };

    let extension_stmts: Vec<TokenStream> = parsed
        .extensions
        .iter()
        .map(|(k, v)| quote!(__out.push((::std::string::String::from(#k), #v));))
        .collect();

    let callback_stmts: Vec<TokenStream> = parsed
        .callbacks
        .iter()
        .map(|cb| {
            let name = &cb.name;
            match &cb.kind {
                CallbackKind::Ref { ref_path } => {
                    let set_summary = cb.summary.as_ref().map(|s| quote!(.summary(#s)));
                    let set_desc = cb.description.as_ref().map(|d| quote!(.description(#d)));
                    quote! {
                        __out.push((
                            ::std::string::String::from(#name),
                            ::laravel_rust_openapi_doc::spec::RefOr::Ref(
                                ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                                    #set_summary
                                    #set_desc,
                            ),
                        ));
                    }
                }
                CallbackKind::Inline {
                    expression,
                    method,
                    operation_id,
                    body,
                    response_status,
                    response_description,
                    response_body,
                } => {
                    let set_op_id = operation_id.as_ref().map(|id| quote!(.operation_id(#id)));
                    let set_summary = cb.summary.as_ref().map(|s| quote!(.summary(#s)));
                    let set_desc = cb.description.as_ref().map(|d| quote!(.description(#d)));
                    let set_body = body.as_ref().map(|body_ty| {
                        quote! {
                            .request_body(::laravel_rust_openapi_doc::spec::RequestBodySpec::json(
                                <#body_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
                            ))
                        }
                    });
                    let response_expr = if let Some(resp_ty) = response_body {
                        quote! {
                            ::laravel_rust_openapi_doc::spec::ResponseSpec::json(
                                #response_description,
                                <#resp_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
                            )
                        }
                    } else {
                        quote! {
                            ::laravel_rust_openapi_doc::spec::ResponseSpec::empty(#response_description)
                        }
                    };
                    quote! {
                        {
                            let __op = ::laravel_rust_openapi_doc::spec::OperationSpec::new()
                                #set_op_id
                                #set_summary
                                #set_desc
                                #set_body
                                .response(#response_status, #response_expr);
                            let mut __path_item = ::laravel_rust_openapi_doc::spec::PathItem::new();
                            __path_item.set_method(#method, __op);
                            __out.push((
                                ::std::string::String::from(#name),
                                ::laravel_rust_openapi_doc::spec::RefOr::Item(
                                    ::laravel_rust_openapi_doc::spec::CallbackSpec::on(#expression, __path_item),
                                ),
                            ));
                        }
                    }
                }
            }
        })
        .collect();

    Ok(quote! {
        #func

        ::laravel_rust_openapi_doc::__private::inventory::submit! {
            ::laravel_rust_openapi_doc::registry::HandlerAnnotation {
                handler_type_id: || {
                    fn __type_id_of<__F: 'static>(_: &__F) -> ::core::any::TypeId {
                        ::core::any::TypeId::of::<__F>()
                    }
                    __type_id_of(&#fn_ident)
                },
                handler_name: || {
                    fn __type_name_of<__F>(_: &__F) -> &'static str {
                        ::core::any::type_name::<__F>()
                    }
                    __type_name_of(&#fn_ident)
                },
                operation_id: #op_id_expr,
                summary: #summary_expr,
                description: #description_expr,
                external_docs: || #external_docs_body,
                tags: &[#(#tags),*],
                deprecated: #deprecated,
                public: #public,
                security: &[#(#security),*],
                parameters: |registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry| {
                    let _ = &registry;
                    let mut __out = ::std::vec::Vec::new();
                    #(#parameter_stmts)*
                    __out
                },
                request_body: |registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                               __body: &mut ::core::option::Option<
                    ::laravel_rust_openapi_doc::spec::RefOr<
                        ::laravel_rust_openapi_doc::spec::RequestBodySpec,
                    >,
                >| {
                    let _ = (&registry, &__body);
                    #request_body_stmt
                },
                responses: |registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry| {
                    let _ = &registry;
                    let mut __out = ::std::vec::Vec::new();
                    #(#response_stmts)*
                    __out
                },
                errors: || {
                    let mut __out = ::std::vec::Vec::new();
                    #(#error_stmts)*
                    __out
                },
                callbacks: |registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry| {
                    let _ = &registry;
                    let mut __out = ::std::vec::Vec::new();
                    #(#callback_stmts)*
                    __out
                },
                extensions: || {
                    let mut __out = ::std::vec::Vec::new();
                    #(#extension_stmts)*
                    __out
                },
            }
        }
    })
}

fn expand_example_expr(ex: &ExampleArg) -> TokenStream {
    let base = match &ex.kind {
        ExampleKind::Value(val) => {
            quote!(::laravel_rust_openapi_doc::spec::ExampleSpec::new(#val))
        }
        ExampleKind::ExternalValue(url) => {
            quote!(::laravel_rust_openapi_doc::spec::ExampleSpec::external(#url))
        }
        ExampleKind::Ref(ref_path) => {
            quote!(::laravel_rust_openapi_doc::spec::ExampleSpec::reference(#ref_path))
        }
    };
    let set_summary = ex.summary.as_ref().map(|s| quote!(.summary(#s)));
    let set_desc = ex.description.as_ref().map(|d| quote!(.description(#d)));
    quote!(#base #set_summary #set_desc)
}

pub(crate) fn expand_parameter_stmt(param: &ParameterArg) -> TokenStream {
    match param {
        ParameterArg::Ref {
            ref_path,
            summary,
            description,
        } => {
            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            quote! {
                __out.push(::laravel_rust_openapi_doc::spec::RefOr::Ref(
                    ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                        #set_summary
                        #set_desc,
                ));
            }
        }
        ParameterArg::Inline {
            name,
            location,
            description,
            required,
            deprecated,
            allow_empty_value,
            style,
            explode,
            allow_reserved,
            schema,
            content_type,
            example,
            examples,
        } => {
            let loc_ident = quote::format_ident!("{}", location);
            let schema_expr = if let Some(ty) = schema {
                quote!(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
            } else {
                quote!(
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "string" })
                )
            };

            let base = if let Some(ct) = content_type {
                quote! {
                    ::laravel_rust_openapi_doc::spec::ParameterSpec::with_content(
                        #name,
                        ::laravel_rust_openapi_doc::spec::ParameterLocation::#loc_ident,
                        #ct,
                        ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(#schema_expr),
                    )
                }
            } else {
                quote! {
                    ::laravel_rust_openapi_doc::spec::ParameterSpec::new(
                        #name,
                        ::laravel_rust_openapi_doc::spec::ParameterLocation::#loc_ident,
                        #schema_expr,
                    )
                }
            };

            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            let set_req = required.map(|r| quote!(.required(#r)));
            let set_dep = deprecated.map(|d| quote!(.deprecated(#d)));
            let set_empty = allow_empty_value.map(|a| quote!(.allow_empty_value(#a)));
            let set_style = style.map(|s| {
                let style_ident = quote::format_ident!("{s}");
                quote!(.style(::laravel_rust_openapi_doc::spec::ParameterStyle::#style_ident))
            });
            let set_explode = explode.map(|e| quote!(.explode(#e)));
            let set_reserved = allow_reserved.map(|a| quote!(.allow_reserved(#a)));
            let set_example = example.as_ref().map(|ex| quote!(.example(#ex)));
            let set_examples: Vec<TokenStream> = examples
                .iter()
                .map(|ex| {
                    let ex_name = &ex.name;
                    let ex_expr = expand_example_expr(ex);
                    quote!(.named_example(#ex_name, #ex_expr))
                })
                .collect();

            quote! {
                __out.push(::laravel_rust_openapi_doc::spec::RefOr::Item(
                    #base
                        #set_desc
                        #set_req
                        #set_dep
                        #set_empty
                        #set_style
                        #set_explode
                        #set_reserved
                        #set_example
                        #(#set_examples)*
                ));
            }
        }
    }
}

fn is_binary_media_type(media_type: &str) -> bool {
    let base = media_type
        .split(';')
        .next()
        .unwrap_or(media_type)
        .trim()
        .to_ascii_lowercase();
    base == "application/octet-stream"
        || base == "application/pdf"
        || base == "application/zip"
        || base == "application/gzip"
        || (base.starts_with("image/") && base != "image/svg+xml")
        || base.starts_with("audio/")
        || base.starts_with("video/")
}

fn expand_media_type_expr(entry: &ResponseContentArg) -> TokenStream {
    let media_type = &entry.media_type;
    let schema_expr = if let Some(body_ty) = &entry.body {
        quote!(<#body_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
    } else if is_binary_media_type(media_type) {
        let base_media_type = media_type.split(';').next().unwrap_or(media_type).trim();
        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
            "type": "string",
            "contentMediaType": #base_media_type
        }))
    } else {
        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
            "type": "string"
        }))
    };
    let set_example = entry.example.as_ref().map(|ex| quote!(.example(#ex)));
    let set_examples: Vec<TokenStream> = entry
        .examples
        .iter()
        .map(|ex| {
            let ex_name = &ex.name;
            let ex_expr = expand_example_expr(ex);
            quote!(.named_example(#ex_name, #ex_expr))
        })
        .collect();
    quote! {
        ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(#schema_expr)
            #set_example
            #(#set_examples)*
    }
}

fn expand_request_body_stmt(req: &RequestBodyArg) -> TokenStream {
    match req {
        RequestBodyArg::Ref {
            ref_path,
            summary,
            description,
        } => {
            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            quote! {
                *__body = ::core::option::Option::Some(::laravel_rust_openapi_doc::spec::RefOr::Ref(
                    ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                        #set_summary
                        #set_desc,
                ));
            }
        }
        RequestBodyArg::Inline {
            description,
            required,
            body,
            content_type,
            example,
            examples,
            contents,
        } => {
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            let required_default = required.unwrap_or(true);

            if !contents.is_empty() {
                let mut iter = contents.iter();
                let first = iter.next().expect("non-empty contents");
                let first_mt = &first.media_type;
                let first_media = expand_media_type_expr(first);
                let rest_entries: Vec<TokenStream> = iter
                    .map(|entry| {
                        let mt = &entry.media_type;
                        let media = expand_media_type_expr(entry);
                        quote!(.content(#mt, #media))
                    })
                    .collect();
                return quote! {
                    *__body = ::core::option::Option::Some(
                        ::laravel_rust_openapi_doc::spec::RefOr::Item(
                            ::laravel_rust_openapi_doc::spec::RequestBodySpec::from_media(#first_mt, #first_media)
                                .required(#required_default)
                                #set_desc
                                #(#rest_entries)*,
                        ),
                    );
                };
            }

            if let Some(body_ty) = body {
                let media_type = content_type.as_deref().unwrap_or("application/json");
                let set_example = example.as_ref().map(|ex| quote!(.example(#ex)));
                let set_examples: Vec<TokenStream> = examples
                    .iter()
                    .map(|ex| {
                        let ex_name = &ex.name;
                        let ex_expr = expand_example_expr(ex);
                        quote!(.named_example(#ex_name, #ex_expr))
                    })
                    .collect();
                return quote! {
                    let __media = ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(
                        <#body_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
                    )
                    #set_example
                    #(#set_examples)*;
                    *__body = ::core::option::Option::Some(
                        ::laravel_rust_openapi_doc::spec::RefOr::Item(
                            ::laravel_rust_openapi_doc::spec::RequestBodySpec::from_media(#media_type, __media)
                                .required(#required_default)
                                #set_desc,
                        ),
                    );
                };
            }

            if let Some(ct) = content_type {
                let mut_desc = description.as_ref().map(|d| {
                    quote!(__existing.description = ::core::option::Option::Some(::std::string::String::from(#d));)
                });
                let mut_req = required.map(|r| quote!(__existing.required = #r;));
                let mut_media_example = example.as_ref().map(|ex| {
                    quote! {
                        __media.examples.clear();
                        __media.example = ::core::option::Option::Some(#ex);
                    }
                });
                let mut_media_examples: Vec<TokenStream> = examples
                    .iter()
                    .map(|ex| {
                        let ex_name = &ex.name;
                        let ex_expr = expand_example_expr(ex);
                        quote! {
                            __media.example = ::core::option::Option::None;
                            __media.examples.insert(
                                ::std::string::String::from(#ex_name),
                                ::laravel_rust_openapi_doc::spec::RefOr::Item(#ex_expr),
                            );
                        }
                    })
                    .collect();

                let fallback_schema = if is_binary_media_type(ct) {
                    let base_media_type = ct.split(';').next().unwrap_or(ct).trim();
                    quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "type": "string",
                        "contentMediaType": #base_media_type
                    }))
                } else {
                    quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "type": "string"
                    }))
                };
                let set_example = example.as_ref().map(|ex| quote!(.example(#ex)));
                let set_examples: Vec<TokenStream> = examples
                    .iter()
                    .map(|ex| {
                        let ex_name = &ex.name;
                        let ex_expr = expand_example_expr(ex);
                        quote!(.named_example(#ex_name, #ex_expr))
                    })
                    .collect();

                return quote! {
                    if let ::core::option::Option::Some(
                        ::laravel_rust_openapi_doc::spec::RefOr::Item(__existing),
                    ) = __body.as_mut()
                        && let ::core::option::Option::Some(__media) = __existing.content.get_mut(#ct)
                    {
                        #mut_media_example
                        #(#mut_media_examples)*
                        #mut_desc
                        #mut_req
                    } else {
                        let __media = ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(#fallback_schema)
                            #set_example
                            #(#set_examples)*;
                        *__body = ::core::option::Option::Some(
                            ::laravel_rust_openapi_doc::spec::RefOr::Item(
                                ::laravel_rust_openapi_doc::spec::RequestBodySpec::from_media(#ct, __media)
                                    .required(#required_default)
                                    #set_desc,
                            ),
                        );
                    }
                };
            }

            // Metadata / example-only augmentation onto an inferred request body.
            let mut_desc = description.as_ref().map(|d| {
                quote!(__existing.description = ::core::option::Option::Some(::std::string::String::from(#d));)
            });
            let mut_req = required.map(|r| quote!(__existing.required = #r;));
            let mut_example = example
                .as_ref()
                .map(|ex| quote!(__existing.apply_example(#ex);));
            let mut_examples: Vec<TokenStream> = examples
                .iter()
                .map(|ex| {
                    let ex_name = &ex.name;
                    let ex_expr = expand_example_expr(ex);
                    quote!(__existing.apply_named_example(::std::string::String::from(#ex_name), #ex_expr);)
                })
                .collect();

            quote! {
                if let ::core::option::Option::Some(
                    ::laravel_rust_openapi_doc::spec::RefOr::Item(__existing),
                ) = __body.as_mut()
                {
                    #mut_desc
                    #mut_req
                    #mut_example
                    #(#mut_examples)*
                }
            }
        }
    }
}

pub(crate) fn expand_response_header_value_expr(kind: &ResponseHeaderKind) -> TokenStream {
    match kind {
        ResponseHeaderKind::Ref {
            ref_path,
            summary,
            description,
        } => {
            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            quote! {
                ::laravel_rust_openapi_doc::spec::RefOr::Ref(
                    ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                        #set_summary
                        #set_desc,
                )
            }
        }
        ResponseHeaderKind::Inline {
            description,
            schema,
            content_type,
            style,
            explode,
            required,
            deprecated,
            example,
            examples,
        } => {
            let schema_expr = if let Some(ty) = schema {
                quote!(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
            } else {
                quote!(
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "string" })
                )
            };
            let base = if let Some(ct) = content_type {
                quote! {
                    ::laravel_rust_openapi_doc::spec::HeaderSpec::with_content(
                        #ct,
                        ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(#schema_expr),
                    )
                }
            } else {
                quote!(::laravel_rust_openapi_doc::spec::HeaderSpec::new(#schema_expr))
            };
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            let set_req = required.map(|r| quote!(.required(#r)));
            let set_dep = deprecated.map(|d| quote!(.deprecated(#d)));
            let set_style = style.map(|s| {
                let style_ident = quote::format_ident!("{s}");
                quote!(.style(::laravel_rust_openapi_doc::spec::ParameterStyle::#style_ident))
            });
            let set_explode = explode.map(|e| quote!(.explode(#e)));
            let set_example = example.as_ref().map(|ex| quote!(.example(#ex)));
            let set_examples: Vec<TokenStream> = examples
                .iter()
                .map(|ex| {
                    let ex_name = &ex.name;
                    let ex_expr = expand_example_expr(ex);
                    quote!(.named_example(#ex_name, #ex_expr))
                })
                .collect();
            quote! {
                ::laravel_rust_openapi_doc::spec::RefOr::Item(
                    #base
                        #set_desc
                        #set_req
                        #set_dep
                        #set_style
                        #set_explode
                        #set_example
                        #(#set_examples)*,
                )
            }
        }
    }
}

pub(crate) fn expand_response_stmt(resp: &ResponseArg) -> TokenStream {
    match resp {
        ResponseArg::Ref {
            status,
            ref_path,
            summary,
            description,
        } => {
            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
            quote! {
                __out.push((
                    ::std::string::String::from(#status),
                    ::laravel_rust_openapi_doc::spec::RefOr::Ref(
                        ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                            #set_summary
                            #set_desc,
                    ),
                ));
            }
        }
        ResponseArg::Inline {
            status,
            description,
            contents,
            headers,
            links,
        } => {
            let set_contents: Vec<TokenStream> = contents
                .iter()
                .map(|entry| {
                    let media_type = &entry.media_type;
                    let media = expand_media_type_expr(entry);
                    quote! {
                        .content(#media_type, #media)
                    }
                })
                .collect();

            let set_headers: Vec<TokenStream> = headers
                .iter()
                .map(|hdr| {
                    let hdr_name = &hdr.name;
                    match &hdr.kind {
                        ResponseHeaderKind::Ref {
                            ref_path,
                            summary,
                            description,
                        } => {
                            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
                            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
                            quote! {
                                .header(
                                    #hdr_name,
                                    ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                                        #set_summary
                                        #set_desc,
                                )
                            }
                        }
                        ResponseHeaderKind::Inline {
                            description,
                            schema,
                            content_type,
                            style,
                            explode,
                            required,
                            deprecated,
                            example,
                            examples,
                        } => {
                            let schema_expr = if let Some(ty) = schema {
                                quote!(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
                            } else {
                                quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "string" }))
                            };
                            let base = if let Some(ct) = content_type {
                                quote! {
                                    ::laravel_rust_openapi_doc::spec::HeaderSpec::with_content(
                                        #ct,
                                        ::laravel_rust_openapi_doc::spec::MediaTypeSpec::new(#schema_expr),
                                    )
                                }
                            } else {
                                quote!(::laravel_rust_openapi_doc::spec::HeaderSpec::new(#schema_expr))
                            };
                            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
                            let set_req = required.map(|r| quote!(.required(#r)));
                            let set_dep = deprecated.map(|d| quote!(.deprecated(#d)));
                            let set_style = style.map(|s| {
                                let style_ident = quote::format_ident!("{s}");
                                quote!(.style(::laravel_rust_openapi_doc::spec::ParameterStyle::#style_ident))
                            });
                            let set_explode = explode.map(|e| quote!(.explode(#e)));
                            let set_example = example.as_ref().map(|ex| quote!(.example(#ex)));
                            let set_examples: Vec<TokenStream> = examples
                                .iter()
                                .map(|ex| {
                                    let ex_name = &ex.name;
                                    let ex_expr = expand_example_expr(ex);
                                    quote!(.named_example(#ex_name, #ex_expr))
                                })
                                .collect();
                            quote! {
                                .header(
                                    #hdr_name,
                                    #base
                                        #set_desc
                                        #set_req
                                        #set_dep
                                        #set_style
                                        #set_explode
                                        #set_example
                                        #(#set_examples)*,
                                )
                            }
                        }
                    }
                })
                .collect();

            let set_links: Vec<TokenStream> = links
                .iter()
                .map(|link| {
                    let link_name = &link.name;
                    match &link.kind {
                        ResponseLinkKind::Ref {
                            ref_path,
                            summary,
                            description,
                        } => {
                            let set_summary = summary.as_ref().map(|s| quote!(.summary(#s)));
                            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
                            quote! {
                                .link(
                                    #link_name,
                                    ::laravel_rust_openapi_doc::spec::Reference::new(#ref_path)
                                        #set_summary
                                        #set_desc,
                                )
                            }
                        }
                        ResponseLinkKind::Inline {
                            operation_id,
                            operation_ref,
                            parameters,
                            request_body,
                            description,
                            server,
                        } => {
                            let base = if let Some(op_id) = operation_id {
                                quote!(::laravel_rust_openapi_doc::spec::LinkSpec::operation_id(#op_id))
                            } else if let Some(op_ref) = operation_ref {
                                quote!(::laravel_rust_openapi_doc::spec::LinkSpec::operation_ref(#op_ref))
                            } else {
                                quote!(::laravel_rust_openapi_doc::spec::LinkSpec::new())
                            };
                            let set_params: Vec<TokenStream> = parameters
                                .iter()
                                .map(|(k, v)| quote!(.parameter(#k, #v)))
                                .collect();
                            let set_req_body =
                                request_body.as_ref().map(|b| quote!(.request_body(#b)));
                            let set_desc = description.as_ref().map(|d| quote!(.description(#d)));
                            let set_server = server.as_ref().map(|u| {
                                quote!(.server(::laravel_rust_openapi_doc::spec::Server::new(#u)))
                            });
                            quote! {
                                .link(
                                    #link_name,
                                    #base
                                        #(#set_params)*
                                        #set_req_body
                                        #set_desc
                                        #set_server,
                                )
                            }
                        }
                    }
                })
                .collect();

            quote! {
                __out.push((
                    ::std::string::String::from(#status),
                    ::laravel_rust_openapi_doc::spec::RefOr::Item(
                        ::laravel_rust_openapi_doc::spec::ResponseSpec::empty(#description)
                            #(#set_contents)*
                            #(#set_headers)*
                            #(#set_links)*,
                    ),
                ));
            }
        }
    }
}

fn option_str(value: Option<&str>) -> TokenStream {
    if let Some(s) = value {
        quote!(::core::option::Option::Some(#s))
    } else {
        quote!(::core::option::Option::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_fn() -> ItemFn {
        syn::parse_quote!(
            async fn subscribe() {}
        )
    }

    #[test]
    fn expands_inline_and_ref_callbacks() {
        let func = dummy_fn();
        let expanded = expand(
            quote! {
                callback(
                    name = "onOrder",
                    expression = "{$request.body#/callbackUrl}",
                    method = "PUT",
                    operation_id = "callbacks.order",
                    summary = "Order event",
                    description = "Sent on order change",
                    body = OrderEvent,
                    response_status = 202,
                    response_description = "Accepted",
                    response_body = AckDto
                ),
                callback(
                    name = "shared",
                    component = "SharedCallback",
                    summary = "Shared override"
                )
            },
            &func,
        )
        .expect("valid callback attributes");

        let rendered = expanded.to_string();
        assert!(rendered.contains("onOrder"));
        assert!(rendered.contains("{$request.body#/callbackUrl}"));
        assert!(rendered.contains("\"put\""));
        assert!(rendered.contains("OrderEvent"));
        assert!(rendered.contains("AckDto"));
        assert!(rendered.contains("#/components/callbacks/SharedCallback"));
    }

    #[test]
    fn rejects_invalid_callback_arguments() {
        let func = dummy_fn();

        let missing_name = expand(quote!(callback(expression = "{$request.body#/url}")), &func)
            .unwrap_err()
            .to_string();
        assert!(missing_name.contains("requires `name = \"...\"`"));

        let missing_target = expand(quote!(callback(name = "ev")), &func)
            .unwrap_err()
            .to_string();
        assert!(missing_target.contains("requires either `expression"));

        let mixed_ref_expr = expand(
            quote!(callback(
                name = "ev",
                component = "Shared",
                expression = "{$request.body#/url}"
            )),
            &func,
        )
        .unwrap_err()
        .to_string();
        assert!(mixed_ref_expr.contains("cannot combine `ref_path`/`component` with `expression`"));

        let mixed_ref_body = expand(
            quote!(callback(
                name = "ev",
                ref_path = "#/components/callbacks/X",
                body = Foo
            )),
            &func,
        )
        .unwrap_err()
        .to_string();
        assert!(mixed_ref_body.contains("cannot also specify"));

        let bad_method = expand(
            quote!(callback(
                name = "ev",
                expression = "{$request.body#/url}",
                method = "connect"
            )),
            &func,
        )
        .unwrap_err()
        .to_string();
        assert!(bad_method.contains("unsupported callback HTTP method `connect`"));
    }

    #[test]
    fn expands_parameters_shorthands_and_non_json_responses() {
        let func = dummy_fn();
        let expanded = expand(
            quote! {
                parameter(
                    name = "tags",
                    in = "query",
                    description = "Filter tags",
                    schema = Vec<String>,
                    style = "pipeDelimited",
                    explode = false,
                    allow_reserved = true,
                    allow_empty_value = false,
                    example(name = "single", summary = "One tag", value = ["rust"]),
                    example(name = "ext", external_value = "https://example.com/tags.json"),
                    example(name = "shared", component = "SharedTags"),
                ),
                parameter(
                    name = "filter",
                    in = "query",
                    content_type = "application/json",
                    schema = FilterDto,
                ),
                header(
                    name = "X-Request-Id",
                    required,
                    deprecated,
                    schema = Uuid,
                    example = "550e8400-e29b-41d4-a716-446655440000",
                ),
                cookie(name = "locale", description = "Locale cookie"),
                query(name = "q", allow_empty_value),
                response(
                    status = 200,
                    description = "Exported invoice",
                    content_type = "application/pdf",
                    header(
                        name = "Content-Disposition",
                        description = "Download filename",
                        required,
                        example = "attachment; filename=\"invoice.pdf\""
                    ),
                    header(name = "X-Pages", schema = u32)
                ),
                response(
                    status = 201,
                    description = "Multi-format",
                    content(content_type = "application/json", body = InvoiceDto),
                    content(content_type = "text/csv", body = String, example = "id\n1"),
                )
            },
            &func,
        )
        .expect("valid parameter and response attributes");

        let rendered = expanded.to_string();
        assert!(rendered.contains("PipeDelimited"));
        assert!(rendered.contains("allow_reserved (true)"));
        assert!(rendered.contains("allow_empty_value (false)"));
        assert!(rendered.contains("#/components/examples/SharedTags"));
        assert!(rendered.contains("with_content"));
        assert!(rendered.contains("FilterDto"));
        assert!(rendered.contains("ParameterLocation :: Header"));
        assert!(rendered.contains("ParameterLocation :: Cookie"));
        assert!(rendered.contains("ParameterLocation :: Query"));
        assert!(rendered.contains("application/pdf"));
        assert!(rendered.contains("\"contentMediaType\""));
        assert!(!rendered.contains("\"binary\""));
        assert!(rendered.contains("Content-Disposition"));
        assert!(rendered.contains("InvoiceDto"));
        assert!(rendered.contains("text/csv"));
    }

    #[test]
    fn rejects_invalid_parameter_and_response_arguments() {
        let func = dummy_fn();

        assert!(
            expand(quote!(parameter(in = "query")), &func)
                .unwrap_err()
                .to_string()
                .contains("requires `name = \"...\"`")
        );
        assert!(
            expand(quote!(parameter(name = "x")), &func)
                .unwrap_err()
                .to_string()
                .contains("requires `in =")
        );
        assert!(
            expand(quote!(parameter(name = "x", in = "body")), &func)
                .unwrap_err()
                .to_string()
                .contains("unsupported parameter location `body`")
        );
        assert!(
            expand(quote!(header(name = "X-Id", in = "header")), &func)
                .unwrap_err()
                .to_string()
                .contains("already implies `in = \"header\"`")
        );
        assert!(
            expand(quote!(query(name = "x", style = "bogus")), &func)
                .unwrap_err()
                .to_string()
                .contains("unsupported parameter style `bogus`")
        );
        assert!(
            expand(
                quote!(query(
                    name = "f",
                    content_type = "application/json",
                    style = "form"
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot combine `content_type`")
        );
        assert!(
            expand(
                quote!(query(
                    name = "q",
                    example = "a",
                    example(name = "b", value = "b")
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot specify both `example = ...` and named `example(...)`")
        );
        assert!(
            expand(
                quote!(query(
                    name = "q",
                    example(name = "e", value = "a", external_value = "https://x")
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot combine `value` and `external_value`")
        );
        assert!(
            expand(
                quote!(response(
                    status = 200,
                    body = String,
                    content(content_type = "text/csv")
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot combine `content(...)`")
        );
        assert!(
            expand(quote!(response(status = 200, example = "hi")), &func)
                .unwrap_err()
                .to_string()
                .contains("requires `body = ...` or `content_type = \"...\"`")
        );
        assert!(
            expand(
                quote!(response(status = 200, content(body = String))),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("requires `content_type = \"...\"`")
        );
        assert!(
            expand(
                quote!(response(status = 200, header(description = "x"))),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("requires `name = \"...\"`")
        );
    }

    #[test]
    fn expands_request_body_augment_explicit_and_json_object_examples() {
        let func = dummy_fn();

        // 1. Metadata + JSON object literal example augmenting an inferred request body
        let augmented = expand(
            quote! {
                request_body(
                    description = "Project creation payload",
                    required = false,
                    example = { "name": "Acme", "count": 3, "nested": { "ok": true } }
                )
            },
            &func,
        )
        .expect("valid request_body augmentation");
        let rendered = augmented.to_string();
        assert!(rendered.contains("Project creation payload"));
        assert!(rendered.contains("apply_example"));
        assert!(rendered.contains("\"name\" : \"Acme\""));

        // 2. Named examples (inline JSON object, externalValue, and component $ref)
        let named = expand(
            quote! {
                request_body(
                    description = "Named body examples",
                    example(
                        name = "minimal",
                        summary = "Minimal",
                        description = "Only required keys",
                        value = { "name": "Min" }
                    ),
                    example(
                        name = "ext",
                        external_value = "https://example.com/body.json"
                    ),
                    example(
                        name = "shared",
                        component = "SharedBody"
                    )
                )
            },
            &func,
        )
        .expect("valid request_body named examples");
        let named_str = named.to_string();
        assert!(named_str.contains("apply_named_example"));
        assert!(named_str.contains("https://example.com/body.json"));
        assert!(named_str.contains("#/components/examples/SharedBody"));

        // 3. Explicit multi-media request body with empty JSON object and JSON array of objects
        let multi = expand(
            quote! {
                request_body(
                    description = "Multi-format import",
                    required,
                    content(
                        content_type = "application/json",
                        body = ImportDto,
                        example = [{ "id": 1 }, {}]
                    ),
                    content(
                        content_type = "text/csv",
                        example = "id\n1"
                    )
                )
            },
            &func,
        )
        .expect("valid multi-media request_body");
        let multi_str = multi.to_string();
        assert!(multi_str.contains("ImportDto"));
        assert!(multi_str.contains("text/csv"));
        assert!(multi_str.contains("{ \"id\" : 1 }"));

        // 4. Empty JSON object literal `{}` emits `json!({})` (not unit `()`)
        let empty_obj = expand(
            quote! {
                request_body(
                    body = EmptyDto,
                    example = {}
                )
            },
            &func,
        )
        .expect("valid empty JSON object example");
        assert!(empty_obj.to_string().contains("json ! ({ })"));
    }

    #[test]
    fn rejects_invalid_request_body_arguments() {
        let func = dummy_fn();

        assert!(
            expand(quote!(request_body()), &func)
                .unwrap_err()
                .to_string()
                .contains("requires at least one field")
        );
        assert!(
            expand(
                quote!(
                    request_body(description = "A"),
                    request_body(description = "B")
                ),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("duplicate `request_body(...)`")
        );
        assert!(
            expand(
                quote!(request_body(
                    example = { "a": 1 },
                    example(name = "b", value = { "b": 2 })
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot specify both `example = ...` and named `example(...)`")
        );
        assert!(
            expand(
                quote!(request_body(
                    body = Foo,
                    content(content_type = "application/json")
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot combine `content(...)`")
        );
        assert!(
            expand(quote!(request_body(body = Foo, schema = Bar)), &func)
                .unwrap_err()
                .to_string()
                .contains("cannot specify both `body` and `schema`")
        );
        assert!(
            expand(quote!(request_body(content(body = Foo))), &func)
                .unwrap_err()
                .to_string()
                .contains("`request_body(content(...))` requires `content_type = \"...\"`")
        );
        assert!(
            expand(quote!(request_body(bogus = "x")), &func)
                .unwrap_err()
                .to_string()
                .contains("unknown `request_body(...)` field `bogus`")
        );
    }

    #[test]
    fn expands_external_docs_extensions_links_header_serialization_and_component_refs() {
        let func = dummy_fn();
        let expanded = expand(
            quote! {
                external_docs(url = "https://docs.example.com/op", description = "Op docs"),
                extension(key = "x-rate-tier", value = "gold"),
                parameter(component = "TenantParam", summary = "Tenant", description = "Tenant ID"),
                request_body(component = "OrderBody", description = "Order payload"),
                response(
                    status = 201,
                    description = "Order created",
                    body = OrderDto,
                    header(
                        name = "X-Tags",
                        style = "simple",
                        explode = true,
                        required,
                        deprecated = false
                    ),
                    header(name = "X-Meta", content_type = "application/json", schema = MetaDto),
                    header(name = "X-Rate", component = "RateHeader", summary = "Rate info"),
                    link(
                        name = "GetOrder",
                        operation_id = "orders.show",
                        parameter(name = "order", value = "$response.body#/id"),
                        request_body = { "include": "items" },
                        description = "Fetch the created order",
                        server = "https://orders.example.com"
                    ),
                    link(name = "SharedLink", component = "OrderLink", description = "Shared")
                ),
                response(status = 404, component = "NotFound", summary = "Missing order")
            },
            &func,
        )
        .expect("valid expanded handler attributes");

        let rendered = expanded.to_string();
        assert!(rendered.contains("https://docs.example.com/op"));
        assert!(rendered.contains("x-rate-tier"));
        assert!(rendered.contains("#/components/parameters/TenantParam"));
        assert!(rendered.contains("#/components/requestBodies/OrderBody"));
        assert!(rendered.contains("#/components/headers/RateHeader"));
        assert!(rendered.contains("#/components/links/OrderLink"));
        assert!(rendered.contains("#/components/responses/NotFound"));
        assert!(rendered.contains("LinkSpec :: operation_id"));
        assert!(rendered.contains("HeaderSpec :: with_content"));
        assert!(rendered.contains("ParameterStyle :: Simple"));
    }

    #[test]
    fn rejects_invalid_link_header_and_ref_arguments() {
        let func = dummy_fn();

        assert!(
            expand(
                quote!(response(
                    status = 200,
                    link(name = "Bad", operation_id = "a", operation_ref = "b")
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot specify both `operation_id` and `operation_ref`")
        );

        assert!(
            expand(
                quote!(response(
                    status = 200,
                    header(
                        name = "X-Bad",
                        content_type = "application/json",
                        style = "simple"
                    )
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("cannot combine `content_type` with `style` or `explode`")
        );

        assert!(
            expand(
                quote!(response(
                    status = 404,
                    component = "NotFound",
                    body = String
                )),
                &func
            )
            .unwrap_err()
            .to_string()
            .contains("may only specify sibling `summary` and `description`")
        );
    }

    #[test]
    fn expands_errors_and_singular_error_arguments() {
        let func = dummy_fn();
        let expanded = expand(
            quote! {
                errors(RunnerPairingError, AuthError),
                error = BillingError
            },
            &func,
        )
        .expect("valid errors attributes");

        let rendered = expanded.to_string();
        assert!(
            rendered.contains("RunnerPairingError as :: laravel_rust_openapi_doc :: OpenApiErrors")
        );
        assert!(rendered.contains("AuthError as :: laravel_rust_openapi_doc :: OpenApiErrors"));
        assert!(rendered.contains("BillingError as :: laravel_rust_openapi_doc :: OpenApiErrors"));
    }
}
