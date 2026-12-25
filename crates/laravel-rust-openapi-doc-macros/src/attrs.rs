//! Parsing helpers for `#[serde(...)]`, `#[validate(...)]`, `#[default]`, `#[openapi(...)]`,
//! and `///` doc comments.

use proc_macro2::{TokenStream, TokenTree};
use quote::quote;
use syn::ext::IdentExt;
use syn::meta::ParseNestedMeta;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Expr, ExprLit, Ident, Lit, LitStr, Meta, Token, braced, bracketed};

/// `#[serde(rename_all = "...")]` rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum RenameRule {
    #[default]
    None,
    LowerCase,
    UpperCase,
    PascalCase,
    CamelCase,
    SnakeCase,
    ScreamingSnakeCase,
    KebabCase,
    ScreamingKebabCase,
}

impl RenameRule {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        match value {
            "lowercase" => Some(Self::LowerCase),
            "UPPERCASE" => Some(Self::UpperCase),
            "PascalCase" => Some(Self::PascalCase),
            "camelCase" => Some(Self::CamelCase),
            "snake_case" => Some(Self::SnakeCase),
            "SCREAMING_SNAKE_CASE" => Some(Self::ScreamingSnakeCase),
            "kebab-case" => Some(Self::KebabCase),
            "SCREAMING-KEBAB-CASE" => Some(Self::ScreamingKebabCase),
            _ => None,
        }
    }

    pub(crate) fn apply_field(self, name: &str) -> String {
        match self {
            Self::None => name.to_owned(),
            Self::LowerCase => name.to_ascii_lowercase(),
            Self::UpperCase => name.to_ascii_uppercase(),
            Self::PascalCase => to_pascal_case(name),
            Self::CamelCase => to_camel_case(name),
            Self::SnakeCase => to_snake_case(name),
            Self::ScreamingSnakeCase => to_snake_case(name).to_ascii_uppercase(),
            Self::KebabCase => to_snake_case(name).replace('_', "-"),
            Self::ScreamingKebabCase => to_snake_case(name).replace('_', "-").to_ascii_uppercase(),
        }
    }

    pub(crate) fn apply_variant(self, name: &str) -> String {
        self.apply_field(name)
    }

    pub(crate) fn as_str(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::LowerCase => Some("lowercase"),
            Self::UpperCase => Some("UPPERCASE"),
            Self::PascalCase => Some("PascalCase"),
            Self::CamelCase => Some("camelCase"),
            Self::SnakeCase => Some("snake_case"),
            Self::ScreamingSnakeCase => Some("SCREAMING_SNAKE_CASE"),
            Self::KebabCase => Some("kebab-case"),
            Self::ScreamingKebabCase => Some("SCREAMING-KEBAB-CASE"),
        }
    }
}

fn to_snake_case(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    let mut prev_is_lower = false;
    for ch in input.chars() {
        if ch.is_uppercase() {
            if prev_is_lower && !out.is_empty() {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
            prev_is_lower = false;
        } else if ch == '-' {
            out.push('_');
            prev_is_lower = false;
        } else {
            out.push(ch);
            prev_is_lower = ch.is_lowercase() || ch.is_ascii_digit();
        }
    }
    out
}

fn to_pascal_case(input: &str) -> String {
    input
        .split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect()
}

fn to_camel_case(input: &str) -> String {
    let pascal = to_pascal_case(input);
    let mut chars = pascal.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Extract concatenated `///` doc comments from attributes, trimmed cleanly.
pub(crate) fn extract_doc_comment(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs {
        if !attr.path().is_ident("doc") {
            continue;
        }
        if let Meta::NameValue(nv) = &attr.meta
            && let Expr::Lit(ExprLit {
                lit: Lit::Str(s), ..
            }) = &nv.value
        {
            let value = s.value();
            lines.push(value.strip_prefix(' ').unwrap_or(&value).to_owned());
        }
    }
    let joined = lines.join("\n").trim().to_owned();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Split a doc comment into `(summary, description)` by first blank line.
pub(crate) fn split_doc_summary_description(doc: &str) -> (Option<String>, Option<String>) {
    let trimmed = doc.trim();
    if trimmed.is_empty() {
        return (None, None);
    }
    if let Some((first, rest)) = trimmed.split_once("\n\n") {
        let summary = first.trim();
        let desc = rest.trim();
        (
            (!summary.is_empty()).then(|| summary.to_owned()),
            (!desc.is_empty()).then(|| desc.to_owned()),
        )
    } else {
        (Some(trimmed.to_owned()), None)
    }
}

/// Parsed `#[openapi(xml(...))]` metadata on a container or field.
#[derive(Debug, Default)]
pub(crate) struct XmlAttr {
    pub(crate) name: Option<String>,
    pub(crate) namespace: Option<String>,
    pub(crate) prefix: Option<String>,
    pub(crate) attribute: Option<bool>,
    pub(crate) wrapped: Option<bool>,
    pub(crate) extensions: Vec<(String, TokenStream)>,
}

/// Parsed `#[openapi(external_docs(...))]` metadata on a container, field, or handler.
#[derive(Debug)]
pub(crate) struct ExternalDocsAttr {
    pub(crate) url: String,
    pub(crate) description: Option<String>,
    pub(crate) extensions: Vec<(String, TokenStream)>,
}

/// Mapping target inside `#[openapi(discriminator(mapping(...)))]`.
#[derive(Debug)]
pub(crate) enum DiscriminatorMappingTarget {
    RefString(String),
    SchemaType(Box<syn::Type>),
}

/// Parsed `#[openapi(discriminator(...))]` metadata on a container or field.
#[derive(Debug)]
pub(crate) struct DiscriminatorAttr {
    pub(crate) property_name: String,
    pub(crate) mappings: Vec<(String, DiscriminatorMappingTarget)>,
    pub(crate) extensions: Vec<(String, TokenStream)>,
}

/// Parsed `#[openapi(additional_properties = ...)]` value.
#[derive(Debug)]
pub(crate) enum AdditionalPropertiesAttr {
    Bool(bool),
    SchemaType(Box<syn::Type>),
}

/// Parsed `#[openapi(pattern_property(pattern = "...", schema = Type))]`.
#[derive(Debug)]
pub(crate) struct PatternPropertyAttr {
    pub(crate) pattern: String,
    pub(crate) schema: Box<syn::Type>,
}

/// Parsed `#[openapi(dependent_required(field = "...", requires = [...]))]`.
#[derive(Debug)]
pub(crate) struct DependentRequiredAttr {
    pub(crate) field: String,
    pub(crate) requires: Vec<String>,
}

/// Parsed `#[openapi(dependent_schema(field = "...", schema = Type))]`.
#[derive(Debug)]
pub(crate) struct DependentSchemaAttr {
    pub(crate) field: String,
    pub(crate) schema: Box<syn::Type>,
}

/// Container-level parsed attributes (`#[serde(...)]`, `#[validate(...)]`, `#[openapi(...)]`).
#[derive(Debug, Default)]
pub(crate) struct ContainerAttrs {
    pub(crate) serde_rename: Option<String>,
    pub(crate) serde_rename_all: RenameRule,
    pub(crate) serde_default: bool,
    pub(crate) serde_deny_unknown_fields: bool,
    pub(crate) serde_transparent: bool,
    pub(crate) serde_tag: Option<String>,
    pub(crate) serde_content: Option<String>,
    pub(crate) serde_untagged: bool,
    pub(crate) validate_authenticated: bool,
    pub(crate) validate_authorize: bool,
    pub(crate) openapi_name: Option<String>,
    pub(crate) openapi_description: Option<String>,
    pub(crate) openapi_inline: bool,
    pub(crate) openapi_deprecated: bool,
    pub(crate) openapi_model: bool,
    pub(crate) openapi_xml: Option<XmlAttr>,
    pub(crate) openapi_external_docs: Option<ExternalDocsAttr>,
    pub(crate) openapi_discriminator: Option<DiscriminatorAttr>,
    pub(crate) openapi_example: Option<TokenStream>,
    pub(crate) openapi_examples: Vec<TokenStream>,
    pub(crate) openapi_min_properties: Option<u64>,
    pub(crate) openapi_max_properties: Option<u64>,
    pub(crate) openapi_additional_properties: Option<AdditionalPropertiesAttr>,
    pub(crate) openapi_pattern_properties: Vec<PatternPropertyAttr>,
    pub(crate) openapi_dependent_required: Vec<DependentRequiredAttr>,
    pub(crate) openapi_dependent_schemas: Vec<DependentSchemaAttr>,
    pub(crate) openapi_extensions: Vec<(String, TokenStream)>,
}

impl ContainerAttrs {
    pub(crate) fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut out = Self::default();
        for attr in attrs {
            if attr.path().is_ident("serde") {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("rename") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.serde_rename = Some(s.value());
                    } else if meta.path.is_ident("rename_all") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        if let Some(rule) = RenameRule::parse(&s.value()) {
                            out.serde_rename_all = rule;
                        }
                    } else if meta.path.is_ident("default") {
                        out.serde_default = true;
                        if meta.input.peek(Token![=]) {
                            let _: syn::LitStr = meta.value()?.parse()?;
                        }
                    } else if meta.path.is_ident("deny_unknown_fields") {
                        out.serde_deny_unknown_fields = true;
                    } else if meta.path.is_ident("transparent") {
                        out.serde_transparent = true;
                    } else if meta.path.is_ident("tag") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.serde_tag = Some(s.value());
                    } else if meta.path.is_ident("content") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.serde_content = Some(s.value());
                    } else if meta.path.is_ident("untagged") {
                        out.serde_untagged = true;
                    } else {
                        skip_meta_value(&meta);
                    }
                    Ok(())
                });
            } else if attr.path().is_ident("validate") {
                parse_container_validate_attr(attr, &mut out);
            } else if attr.path().is_ident("openapi") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("name") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.openapi_name = Some(s.value());
                    } else if meta.path.is_ident("description") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.openapi_description = Some(s.value());
                    } else if meta.path.is_ident("inline") {
                        out.openapi_inline = true;
                    } else if meta.path.is_ident("deprecated") {
                        out.openapi_deprecated = true;
                    } else if meta.path.is_ident("model") {
                        out.openapi_model = true;
                    } else if meta.path.is_ident("xml") {
                        out.openapi_xml = Some(parse_xml_meta(&meta)?);
                    } else if meta.path.is_ident("external_docs") {
                        out.openapi_external_docs = Some(parse_external_docs_meta(&meta)?);
                    } else if meta.path.is_ident("discriminator") {
                        out.openapi_discriminator = Some(parse_discriminator_meta(&meta)?);
                    } else if meta.path.is_ident("example") {
                        out.openapi_example = Some(parse_json_value_expr(meta.value()?)?);
                    } else if meta.path.is_ident("examples") {
                        out.openapi_examples
                            .extend(parse_json_array_items(meta.value()?)?);
                    } else if meta.path.is_ident("min_properties") {
                        let lit: syn::LitInt = meta.value()?.parse()?;
                        out.openapi_min_properties = Some(lit.base10_parse::<u64>()?);
                    } else if meta.path.is_ident("max_properties") {
                        let lit: syn::LitInt = meta.value()?.parse()?;
                        out.openapi_max_properties = Some(lit.base10_parse::<u64>()?);
                    } else if meta.path.is_ident("additional_properties") {
                        out.openapi_additional_properties =
                            Some(parse_additional_properties_value(meta.value()?)?);
                    } else if meta.path.is_ident("pattern_property") {
                        out.openapi_pattern_properties
                            .push(parse_pattern_property_meta(&meta)?);
                    } else if meta.path.is_ident("dependent_required") {
                        out.openapi_dependent_required
                            .push(parse_dependent_required_meta(&meta)?);
                    } else if meta.path.is_ident("dependent_schema") {
                        out.openapi_dependent_schemas
                            .push(parse_dependent_schema_meta(&meta)?);
                    } else if meta.path.is_ident("extension") {
                        out.openapi_extensions.push(parse_extension_meta(&meta)?);
                    } else {
                        return Err(meta.error("unsupported `#[openapi(...)]` container option"));
                    }
                    Ok(())
                })?;
            }
        }
        Ok(out)
    }
}

/// Parsed `#[openapi(encoding(...))]` metadata on a struct field.
#[derive(Debug, Default)]
pub(crate) struct FieldEncodingAttr {
    pub(crate) content_type: Option<String>,
    /// Variant name on `laravel_rust_openapi_doc::spec::EncodingStyle`.
    pub(crate) style: Option<&'static str>,
    pub(crate) explode: Option<bool>,
    pub(crate) allow_reserved: Option<bool>,
    pub(crate) headers: Vec<FieldEncodingHeaderAttr>,
}

/// Parsed `header(...)` entry inside `#[openapi(encoding(...))]`.
#[derive(Debug)]
pub(crate) struct FieldEncodingHeaderAttr {
    pub(crate) name: String,
    pub(crate) description: Option<String>,
    pub(crate) schema: Option<syn::Type>,
}

/// Field-level parsed attributes (`#[serde(...)]`, `#[validate(...)]`, `#[transform(...)]`,
/// `#[default]`, `#[openapi(...)]`).
#[derive(Debug, Default)]
pub(crate) struct FieldAttrs {
    pub(crate) serde_rename: Option<String>,
    pub(crate) serde_skip: bool,
    pub(crate) serde_skip_deserializing: bool,
    pub(crate) serde_skip_serializing_if: bool,
    pub(crate) serde_skip_serializing_if_path: Option<String>,
    pub(crate) serde_default: bool,
    pub(crate) serde_default_fn: Option<syn::Path>,
    pub(crate) serde_flatten: bool,
    pub(crate) has_default_attr: bool,
    pub(crate) default_literal: Option<TokenStream>,
    pub(crate) validate_required: bool,
    pub(crate) validate_confirmed: bool,
    pub(crate) validate_alpha: bool,
    pub(crate) validate_alpha_num: bool,
    pub(crate) validate_alpha_dash: bool,
    pub(crate) validate_ascii: bool,
    pub(crate) title: Option<String>,
    pub(crate) format: Option<String>,
    pub(crate) content_encoding: Option<String>,
    pub(crate) content_media_type: Option<String>,
    pub(crate) content_schema: Option<Box<syn::Type>>,
    pub(crate) validate_mimes: Vec<String>,
    pub(crate) pattern: Option<String>,
    pub(crate) not_pattern: Option<String>,
    pub(crate) min_length: Option<u64>,
    pub(crate) max_length: Option<u64>,
    pub(crate) minimum: Option<TokenStream>,
    pub(crate) maximum: Option<TokenStream>,
    pub(crate) exclusive_minimum: Option<TokenStream>,
    pub(crate) exclusive_maximum: Option<TokenStream>,
    pub(crate) multiple_of: Option<TokenStream>,
    pub(crate) min_items: Option<u64>,
    pub(crate) max_items: Option<u64>,
    pub(crate) unique_items: bool,
    pub(crate) min_properties: Option<u64>,
    pub(crate) max_properties: Option<u64>,
    pub(crate) additional_properties: Option<AdditionalPropertiesAttr>,
    pub(crate) pattern_properties: Vec<PatternPropertyAttr>,
    pub(crate) dependent_required: Vec<DependentRequiredAttr>,
    pub(crate) dependent_schemas: Vec<DependentSchemaAttr>,
    pub(crate) enum_values: Vec<TokenStream>,
    pub(crate) not_enum_values: Vec<TokenStream>,
    pub(crate) contains_values: Vec<TokenStream>,
    pub(crate) not_contains_values: Vec<TokenStream>,
    pub(crate) property_names: Vec<String>,
    pub(crate) required_keys: Vec<String>,
    pub(crate) each: Option<Box<Self>>,
    pub(crate) rule_notes: Vec<String>,
    pub(crate) openapi_skip: bool,
    pub(crate) openapi_description: Option<String>,
    pub(crate) openapi_example: Option<TokenStream>,
    pub(crate) openapi_examples: Vec<TokenStream>,
    pub(crate) openapi_deprecated: bool,
    pub(crate) openapi_read_only: bool,
    pub(crate) openapi_write_only: bool,
    pub(crate) openapi_required: Option<bool>,
    pub(crate) openapi_encoding: Option<FieldEncodingAttr>,
    pub(crate) openapi_xml: Option<XmlAttr>,
    pub(crate) openapi_external_docs: Option<ExternalDocsAttr>,
    pub(crate) openapi_discriminator: Option<DiscriminatorAttr>,
    pub(crate) openapi_extensions: Vec<(String, TokenStream)>,
}

impl FieldAttrs {
    pub(crate) fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut out = Self::default();

        for attr in attrs {
            if attr.path().is_ident("serde") {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("rename") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.serde_rename = Some(s.value());
                    } else if meta.path.is_ident("skip") || meta.path.is_ident("skip_serializing") {
                        out.serde_skip = true;
                    } else if meta.path.is_ident("skip_deserializing") {
                        out.serde_skip_deserializing = true;
                    } else if meta.path.is_ident("skip_serializing_if") {
                        out.serde_skip_serializing_if = true;
                        if meta.input.peek(Token![=]) {
                            let s: syn::LitStr = meta.value()?.parse()?;
                            out.serde_skip_serializing_if_path = Some(s.value());
                        }
                    } else if meta.path.is_ident("default") {
                        out.serde_default = true;
                        if meta.input.peek(Token![=]) {
                            let s: syn::LitStr = meta.value()?.parse()?;
                            if let Ok(path) = syn::parse_str::<syn::Path>(&s.value()) {
                                out.serde_default_fn = Some(path);
                            }
                        }
                    } else if meta.path.is_ident("flatten") {
                        out.serde_flatten = true;
                    } else {
                        skip_meta_value(&meta);
                    }
                    Ok(())
                });
            } else if attr.path().is_ident("default") {
                out.has_default_attr = true;
                if let Meta::NameValue(nv) = &attr.meta
                    && let Some(json_tokens) = expr_to_json_tokens(&nv.value)
                {
                    out.default_literal = Some(json_tokens);
                }
            } else if attr.path().is_ident("validate") {
                parse_validate_attr(attr, &mut out);
            } else if attr.path().is_ident("transform") {
                parse_transform_attr(attr, &mut out);
            } else if attr.path().is_ident("openapi") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("skip") {
                        out.openapi_skip = true;
                    } else if meta.path.is_ident("description") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.openapi_description = Some(s.value());
                    } else if meta.path.is_ident("format") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.format = Some(s.value());
                    } else if meta.path.is_ident("content_encoding") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.content_encoding = Some(s.value());
                    } else if meta.path.is_ident("content_media_type") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.content_media_type = Some(s.value());
                    } else if meta.path.is_ident("content_schema") {
                        let ty: syn::Type = meta.value()?.parse()?;
                        out.content_schema = Some(Box::new(ty));
                    } else if meta.path.is_ident("pattern") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.pattern = Some(s.value());
                    } else if meta.path.is_ident("exclusive_minimum") {
                        let expr: Expr = meta.value()?.parse()?;
                        out.exclusive_minimum =
                            Some(expr_to_json_tokens(&expr).ok_or_else(|| {
                                syn::Error::new_spanned(
                                    expr,
                                    "`exclusive_minimum` expects a numeric literal",
                                )
                            })?);
                    } else if meta.path.is_ident("exclusive_maximum") {
                        let expr: Expr = meta.value()?.parse()?;
                        out.exclusive_maximum =
                            Some(expr_to_json_tokens(&expr).ok_or_else(|| {
                                syn::Error::new_spanned(
                                    expr,
                                    "`exclusive_maximum` expects a numeric literal",
                                )
                            })?);
                    } else if meta.path.is_ident("min_properties") {
                        let lit: syn::LitInt = meta.value()?.parse()?;
                        out.min_properties = Some(lit.base10_parse::<u64>()?);
                    } else if meta.path.is_ident("max_properties") {
                        let lit: syn::LitInt = meta.value()?.parse()?;
                        out.max_properties = Some(lit.base10_parse::<u64>()?);
                    } else if meta.path.is_ident("additional_properties") {
                        out.additional_properties =
                            Some(parse_additional_properties_value(meta.value()?)?);
                    } else if meta.path.is_ident("pattern_property") {
                        out.pattern_properties
                            .push(parse_pattern_property_meta(&meta)?);
                    } else if meta.path.is_ident("dependent_required") {
                        out.dependent_required
                            .push(parse_dependent_required_meta(&meta)?);
                    } else if meta.path.is_ident("dependent_schema") {
                        out.dependent_schemas
                            .push(parse_dependent_schema_meta(&meta)?);
                    } else if meta.path.is_ident("example") {
                        out.openapi_example = Some(parse_json_value_expr(meta.value()?)?);
                    } else if meta.path.is_ident("examples") {
                        out.openapi_examples
                            .extend(parse_json_array_items(meta.value()?)?);
                    } else if meta.path.is_ident("default") {
                        let expr: Expr = meta.value()?.parse()?;
                        out.has_default_attr = true;
                        out.default_literal =
                            Some(expr_to_json_tokens(&expr).unwrap_or_else(|| {
                                quote!(
                                    ::laravel_rust_openapi_doc::__private::serde_json::json!(#expr)
                                )
                            }));
                    } else if meta.path.is_ident("deprecated") {
                        out.openapi_deprecated = true;
                    } else if meta.path.is_ident("read_only") {
                        out.openapi_read_only = true;
                    } else if meta.path.is_ident("write_only") {
                        out.openapi_write_only = true;
                    } else if meta.path.is_ident("required") {
                        out.openapi_required = Some(true);
                    } else if meta.path.is_ident("optional") {
                        out.openapi_required = Some(false);
                    } else if meta.path.is_ident("encoding") {
                        let enc = out
                            .openapi_encoding
                            .get_or_insert_with(FieldEncodingAttr::default);
                        parse_encoding_attr(&meta, enc)?;
                    } else if meta.path.is_ident("xml") {
                        out.openapi_xml = Some(parse_xml_meta(&meta)?);
                    } else if meta.path.is_ident("external_docs") {
                        out.openapi_external_docs = Some(parse_external_docs_meta(&meta)?);
                    } else if meta.path.is_ident("discriminator") {
                        out.openapi_discriminator = Some(parse_discriminator_meta(&meta)?);
                    } else if meta.path.is_ident("extension") {
                        out.openapi_extensions.push(parse_extension_meta(&meta)?);
                    } else {
                        return Err(meta.error("unsupported `#[openapi(...)]` field option"));
                    }
                    Ok(())
                })?;
            }
        }

        if out.serde_skip_deserializing {
            out.openapi_read_only = true;
        }

        finalize_alpha_ascii(&mut out);

        Ok(out)
    }

    /// Returns `true` when `#[serde(skip_serializing_if = "...")]` targets `Option::is_none`
    /// (including `std::option::Option::is_none` and `core::option::Option::is_none`, with or
    /// without a leading `::`).
    pub(crate) fn is_skip_serializing_if_option_is_none(&self) -> bool {
        self.serde_skip_serializing_if_path
            .as_deref()
            .is_some_and(is_option_is_none_path)
    }
}

pub(crate) fn is_option_is_none_path(path: &str) -> bool {
    let Ok(parsed) = syn::parse_str::<syn::Path>(path.trim()) else {
        return false;
    };
    let segments: Vec<String> = parsed
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let seg_refs: Vec<&str> = segments.iter().map(String::as_str).collect();
    matches!(
        seg_refs.as_slice(),
        ["Option", "is_none"] | ["std" | "core", "option", "Option", "is_none"]
    )
}

/// Resolve `alpha` / `alpha_num` / `alpha_dash` with respect to `ascii`:
/// In Laravel Rust, `alpha`, `alpha_num`, and `alpha_dash` accept Unicode letters unless
/// combined with `ascii`. Only emit ASCII-restricted regex patterns when `ascii` is present.
fn finalize_alpha_ascii(out: &mut FieldAttrs) {
    if out.pattern.is_none() {
        if out.validate_ascii {
            if out.validate_alpha_dash {
                out.pattern = Some("^[A-Za-z0-9_-]+$".to_owned());
            } else if out.validate_alpha_num {
                out.pattern = Some("^[A-Za-z0-9]+$".to_owned());
            } else if out.validate_alpha {
                out.pattern = Some("^[A-Za-z]+$".to_owned());
            } else {
                out.rule_notes.push("ASCII characters only".to_owned());
            }
        } else if out.validate_alpha_dash {
            out.rule_notes
                .push("letters, numbers, dashes, and underscores only".to_owned());
        } else if out.validate_alpha_num {
            out.rule_notes.push("letters and numbers only".to_owned());
        } else if out.validate_alpha {
            out.rule_notes.push("letters only".to_owned());
        }
    }
}

fn parse_transform_attr(attr: &Attribute, out: &mut FieldAttrs) {
    let Meta::List(list) = &attr.meta else {
        return;
    };
    if let Ok(ident) = syn::parse2::<Ident>(list.tokens.clone()) {
        match ident.to_string().as_str() {
            "lowercase" => out.rule_notes.push("normalized to lowercase".to_owned()),
            "uppercase" => out.rule_notes.push("normalized to uppercase".to_owned()),
            _ => {}
        }
    }
}

/// Variant-level parsed attributes (`#[serde(...)]`, `#[openapi(...)]`).
#[derive(Debug, Default)]
pub(crate) struct VariantAttrs {
    pub(crate) serde_rename: Option<String>,
    pub(crate) serde_skip: bool,
    pub(crate) serde_deny_unknown_fields: bool,
    pub(crate) openapi_skip: bool,
    pub(crate) openapi_description: Option<String>,
    pub(crate) openapi_deprecated: bool,
}

impl VariantAttrs {
    pub(crate) fn parse(attrs: &[Attribute]) -> syn::Result<Self> {
        let mut out = Self::default();
        for attr in attrs {
            if attr.path().is_ident("serde") {
                let _ = attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("rename") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.serde_rename = Some(s.value());
                    } else if meta.path.is_ident("skip") {
                        out.serde_skip = true;
                    } else if meta.path.is_ident("deny_unknown_fields") {
                        out.serde_deny_unknown_fields = true;
                    } else {
                        skip_meta_value(&meta);
                    }
                    Ok(())
                });
            } else if attr.path().is_ident("openapi") {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("skip") {
                        out.openapi_skip = true;
                    } else if meta.path.is_ident("description") {
                        let s: syn::LitStr = meta.value()?.parse()?;
                        out.openapi_description = Some(s.value());
                    } else if meta.path.is_ident("deprecated") {
                        out.openapi_deprecated = true;
                    } else {
                        return Err(meta.error("unsupported `#[openapi(...)]` variant option"));
                    }
                    Ok(())
                })?;
            }
        }
        Ok(out)
    }
}

/// Split a `TokenStream` on top-level commas without descending into parenthesized/bracketed/braced groups.
fn split_top_level_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let mut parts = Vec::new();
    let mut current = Vec::new();
    for tt in tokens {
        if let TokenTree::Punct(p) = &tt
            && p.as_char() == ','
        {
            if !current.is_empty() {
                parts.push(current.into_iter().collect());
                current = Vec::new();
            }
            continue;
        }
        current.push(tt);
    }
    if !current.is_empty() {
        parts.push(current.into_iter().collect());
    }
    parts
}

/// Parse Laravel's `#[validate(...)]` attribute entries into JSON Schema constraints.
///
/// Splits on top-level commas so chained `.message(...)`, `.label(...)`, `ignore = ...`,
/// `filter = ...`, or custom rule expressions never cause sibling rules to be dropped.
fn parse_validate_attr(attr: &Attribute, out: &mut FieldAttrs) {
    let Meta::List(list) = &attr.meta else {
        return;
    };
    parse_validate_tokens(list.tokens.clone(), out);
}

fn parse_validate_tokens(tokens: TokenStream, out: &mut FieldAttrs) {
    for entry_tokens in split_top_level_commas(tokens) {
        let _ = (|input: syn::parse::ParseStream<'_>| -> syn::Result<()> {
            let ident = Ident::parse_any(input)?;
            // Custom rule paths like `my_pkg::Slug` or `Slug::new()`: skip cleanly.
            if input.peek(Token![::]) {
                let _ = input.parse::<TokenStream>();
                return Ok(());
            }
            let raw_name = ident.to_string();
            let name = raw_name.strip_prefix("r#").unwrap_or(&raw_name);

            // Key-value settings such as `label = "..."` or `invalid = "..."`.
            if input.peek(Token![=]) {
                let _ = input.parse::<Token![=]>()?;
                if name == "label"
                    && let Ok(lit) = input.parse::<syn::LitStr>()
                {
                    out.title = Some(lit.value());
                }
                let _ = input.parse::<TokenStream>();
                return Ok(());
            }

            // Optional parenthesized argument list (`rule(...)`).
            let args_tokens = if input.peek(syn::token::Paren) {
                let content;
                syn::parenthesized!(content in input);
                Some(content.parse::<TokenStream>()?)
            } else {
                None
            };

            // Inspect chained methods (e.g. `.label("tag")` on `each(...)` / `each`, while
            // ignoring `.message(...)` / `.invalid(...)`).
            let chained_label = extract_chained_label(input).ok().flatten();

            if name == "each" {
                let inner = out
                    .each
                    .get_or_insert_with(|| Box::new(FieldAttrs::default()));
                if let Some(inner_tokens) = args_tokens {
                    parse_validate_tokens(inner_tokens, inner);
                    finalize_alpha_ascii(inner);
                }
                if let Some(label) = chained_label {
                    inner.title = Some(label);
                }
                return Ok(());
            }

            apply_validate_rule(name, args_tokens, out);
            Ok(())
        })
        .parse2(entry_tokens);
    }
}

/// Drain trailing chained calls like `.label("tag").invalid("...")` and return any `.label(...)`.
fn extract_chained_label(input: syn::parse::ParseStream<'_>) -> syn::Result<Option<String>> {
    let mut found = None;
    while input.peek(Token![.]) {
        let _ = input.parse::<Token![.]>()?;
        let Ok(method) = Ident::parse_any(input) else {
            break;
        };
        if input.peek(syn::token::Paren) {
            let content;
            syn::parenthesized!(content in input);
            if method == "label"
                && let Ok(lit) = content.parse::<syn::LitStr>()
            {
                found = Some(lit.value());
            }
            let _ = content.parse::<TokenStream>();
        }
    }
    let _ = input.parse::<TokenStream>();
    Ok(found)
}

#[allow(clippy::too_many_lines)]
fn apply_validate_rule(name: &str, args_tokens: Option<TokenStream>, out: &mut FieldAttrs) {
    let Some(tokens) = args_tokens else {
        match name {
            "required" => out.validate_required = true,
            "confirmed" => out.validate_confirmed = true,
            "email" => out.format = Some("email".to_owned()),
            "url" => out.format = Some("uri".to_owned()),
            "uuid" => out.format = Some("uuid".to_owned()),
            "ulid" => out.format = Some("ulid".to_owned()),
            "ipv4" => out.format = Some("ipv4".to_owned()),
            "ipv6" => out.format = Some("ipv6".to_owned()),
            "ip" => out.rule_notes.push("valid IP address".to_owned()),
            "mac_address" => {
                if out.pattern.is_none() {
                    out.pattern = Some(
                        r"^(([0-9A-Fa-f]{2}:){5}[0-9A-Fa-f]{2}|([0-9A-Fa-f]{2}-){5}[0-9A-Fa-f]{2}|([0-9A-Fa-f]{4}\.){2}[0-9A-Fa-f]{4})$"
                            .to_owned(),
                    );
                }
            }
            "json" => {
                if out.content_media_type.is_none() {
                    out.content_media_type = Some("application/json".to_owned());
                }
                out.rule_notes.push("must be valid JSON".to_owned());
            }
            "date" => out.format = Some("date".to_owned()),
            "datetime" => out.format = Some("date-time".to_owned()),
            "timezone" => out.rule_notes.push("valid IANA timezone".to_owned()),
            "after_today" => out.rule_notes.push("must be after today".to_owned()),
            "today_or_after" => out.rule_notes.push("must be today or later".to_owned()),
            "before_today" => out.rule_notes.push("must be before today".to_owned()),
            "today_or_before" => out.rule_notes.push("must be today or earlier".to_owned()),
            "hex_color" => {
                out.pattern = Some(
                    "^#([A-Fa-f0-9]{8}|[A-Fa-f0-9]{6}|[A-Fa-f0-9]{4}|[A-Fa-f0-9]{3})$".to_owned(),
                );
            }
            "alpha" => out.validate_alpha = true,
            "alpha_num" => out.validate_alpha_num = true,
            "alpha_dash" => out.validate_alpha_dash = true,
            "ascii" => out.validate_ascii = true,
            "distinct" => out.unique_items = true,
            "list" => out.rule_notes.push("must be a list".to_owned()),
            "accepted" => out.rule_notes.push("must be accepted".to_owned()),
            "declined" => out.rule_notes.push("must be declined".to_owned()),
            "base64" => {
                if out.content_encoding.is_none() {
                    out.content_encoding = Some("base64".to_owned());
                }
            }
            "lowercase" => out.rule_notes.push("must be lowercase".to_owned()),
            "uppercase" => out.rule_notes.push("must be uppercase".to_owned()),
            "password" => out.format = Some("password".to_owned()),
            "current_password" => {
                out.format = Some("password".to_owned());
                out.rule_notes
                    .push("must match current password".to_owned());
            }
            "filled" => out
                .rule_notes
                .push("must not be empty when present".to_owned()),
            "present" => out.rule_notes.push("must be present".to_owned()),
            "missing" => out.rule_notes.push("must be omitted".to_owned()),
            "prohibited" => out.rule_notes.push("must be omitted or empty".to_owned()),
            "file" => out.rule_notes.push("must be an uploaded file".to_owned()),
            "image" => {
                out.content_media_type = Some("image/*".to_owned());
                out.rule_notes.push("must be an image".to_owned());
            }
            _ => {}
        }
        return;
    };

    // Rules whose arguments may include non-Expr syntax like `min = 12, symbols` or `ignore = route(...)`.
    match name {
        "unique" => {
            out.rule_notes.push("must be unique".to_owned());
            return;
        }
        "exists" => {
            out.rule_notes
                .push("must reference an existing record".to_owned());
            return;
        }
        "password" => {
            out.format = Some("password".to_owned());
            parse_password_options(tokens, out);
            return;
        }
        _ => {}
    }

    let args_parser = Punctuated::<Expr, Token![,]>::parse_terminated;
    let args: Vec<Expr> = args_parser
        .parse2(tokens)
        .map_or_default(|p| p.into_iter().collect());

    match name {
        "url" => {
            out.format = Some("uri".to_owned());
            let schemes = collect_string_args(&args);
            if !schemes.is_empty() {
                out.rule_notes
                    .push(format!("allowed URL schemes: {}", schemes.join(", ")));
            }
        }
        "uuid" => {
            out.format = Some("uuid".to_owned());
            if let Some(version) = args.first().and_then(expr_as_u64) {
                out.rule_notes.push(format!("UUID v{version}"));
            }
        }
        "min_length" | "min_digits" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.min_length = Some(n);
            }
        }
        "max_length" | "max_digits" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.max_length = Some(n);
            }
        }
        "digits" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.min_length = Some(n);
                out.max_length = Some(n);
                out.pattern = Some("^[0-9]+$".to_owned());
            }
        }
        "digits_between" => {
            if let Some(min) = args.first().and_then(expr_as_u64) {
                out.min_length = Some(min);
            }
            if let Some(max) = args.get(1).and_then(expr_as_u64) {
                out.max_length = Some(max);
            }
            out.pattern = Some("^[0-9]+$".to_owned());
        }
        "min_value" => {
            if let Some(v) = args.first().and_then(expr_to_json_tokens) {
                out.minimum = Some(v);
            }
        }
        "max_value" => {
            if let Some(v) = args.first().and_then(expr_to_json_tokens) {
                out.maximum = Some(v);
            }
        }
        "between" => {
            if let Some(min) = args.first().and_then(expr_to_json_tokens) {
                out.minimum = Some(min);
            }
            if let Some(max) = args.get(1).and_then(expr_to_json_tokens) {
                out.maximum = Some(max);
            }
        }
        "multiple_of" => {
            if let Some(v) = args.first().and_then(expr_to_json_tokens) {
                out.multiple_of = Some(v);
            }
        }
        "decimal" => {
            if let Some(min) = args.first().and_then(expr_as_u64) {
                if let Some(max) = args.get(1).and_then(expr_as_u64) {
                    out.rule_notes
                        .push(format!("{min} to {max} decimal places"));
                } else {
                    out.rule_notes.push(format!("exactly {min} decimal places"));
                }
            }
        }
        "gt" => push_field_comparison(&args, "must be greater than", out),
        "gte" => push_field_comparison(&args, "must be greater than or equal to", out),
        "lt" => push_field_comparison(&args, "must be less than", out),
        "lte" => push_field_comparison(&args, "must be less than or equal to", out),
        "same" => push_field_comparison(&args, "must match", out),
        "different" => push_field_comparison(&args, "must differ from", out),
        "after" => push_field_comparison(&args, "must be after", out),
        "after_or_equal" => push_field_comparison(&args, "must be on or after", out),
        "before" => push_field_comparison(&args, "must be before", out),
        "before_or_equal" => push_field_comparison(&args, "must be on or before", out),
        "date_equals" => push_field_comparison(&args, "must equal date", out),
        "date_format" => {
            let fmts = collect_string_args(&args);
            if !fmts.is_empty() {
                out.rule_notes
                    .push(format!("date format: {}", fmts.join(" or ")));
            }
        }
        "min_items" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.min_items = Some(n);
            }
        }
        "max_items" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.max_items = Some(n);
            }
        }
        "regex" => {
            if let Some(s) = args.first().and_then(expr_as_str) {
                out.pattern = Some(normalize_regex_anchors(&s));
            }
        }
        "not_regex" => {
            if let Some(s) = args.first().and_then(expr_as_str) {
                out.not_pattern = Some(normalize_regex_anchors(&s));
            }
        }
        "one_of" | "in_list" | "allowed_values" => {
            collect_list_literals(&args, &mut out.enum_values);
        }
        "not_one_of" => {
            collect_list_literals(&args, &mut out.not_enum_values);
        }
        "contains" => {
            collect_list_literals(&args, &mut out.contains_values);
        }
        "doesnt_contain" => {
            collect_list_literals(&args, &mut out.not_contains_values);
        }
        "allowed_keys" => {
            out.property_names.extend(collect_string_args(&args));
        }
        "required_keys" => {
            out.required_keys.extend(collect_string_args(&args));
        }
        "starts_with" => push_string_list_note(&args, "must start with", out),
        "ends_with" => push_string_list_note(&args, "must end with", out),
        "doesnt_start_with" => push_string_list_note(&args, "must not start with", out),
        "doesnt_end_with" => push_string_list_note(&args, "must not end with", out),
        "mimes" => {
            let mimes = collect_string_args(&args);
            for mime in &mimes {
                if mime.contains('/') && !out.validate_mimes.iter().any(|m| m == mime) {
                    out.validate_mimes.push(mime.clone());
                }
            }
            if mimes.len() == 1 && mimes[0].contains('/') && out.content_media_type.is_none() {
                out.content_media_type = Some(mimes[0].clone());
            }
            if !mimes.is_empty() {
                out.rule_notes
                    .push(format!("allowed MIME types: {}", mimes.join(", ")));
            }
        }
        "extensions" => push_string_list_note(&args, "allowed extensions", out),
        "min_kilobytes" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.rule_notes.push(format!("minimum file size: {n} KB"));
            }
        }
        "max_kilobytes" => {
            if let Some(n) = args.first().and_then(expr_as_u64) {
                out.rule_notes.push(format!("maximum file size: {n} KB"));
            }
        }
        // Conditional field-value rules (`rule(other_field, value_or_values)`)
        "required_if" => push_conditional_note(&args, "required if", out),
        "required_unless" => push_conditional_note(&args, "required unless", out),
        "prohibited_if" => push_conditional_note(&args, "prohibited if", out),
        "prohibited_unless" => push_conditional_note(&args, "prohibited unless", out),
        "present_if" => push_conditional_note(&args, "must be present if", out),
        "present_unless" => push_conditional_note(&args, "must be present unless", out),
        "missing_if" => push_conditional_note(&args, "must be omitted if", out),
        "missing_unless" => push_conditional_note(&args, "must be omitted unless", out),
        "accepted_if" => push_conditional_note(&args, "must be accepted if", out),
        "declined_if" => push_conditional_note(&args, "must be declined if", out),
        // Conditional accepted/declined single-reference rules
        "required_if_accepted" => push_ref_suffix_note(&args, "required if", "is accepted", out),
        "required_if_declined" => push_ref_suffix_note(&args, "required if", "is declined", out),
        "prohibited_if_accepted" => {
            push_ref_suffix_note(&args, "prohibited if", "is accepted", out);
        }
        "prohibited_if_declined" => {
            push_ref_suffix_note(&args, "prohibited if", "is declined", out);
        }
        // Multi-reference conditional rules
        "required_with" => push_multi_ref_note(&args, "required when any of", "is present", out),
        "required_with_all" => {
            push_multi_ref_note(&args, "required when all of", "are present", out);
        }
        "required_without" => push_multi_ref_note(&args, "required when any of", "is absent", out),
        "required_without_all" => {
            push_multi_ref_note(&args, "required when all of", "are absent", out);
        }
        "present_with" => {
            push_multi_ref_note(&args, "must be present when any of", "is present", out);
        }
        "present_with_all" => {
            push_multi_ref_note(&args, "must be present when all of", "are present", out);
        }
        "missing_with" => {
            push_multi_ref_note(&args, "must be omitted when any of", "is present", out);
        }
        "missing_with_all" => {
            push_multi_ref_note(&args, "must be omitted when all of", "are present", out);
        }
        "prohibits" => push_multi_ref_note(&args, "prohibits", "when present", out),
        _ => {}
    }
}

fn collect_string_args(args: &[Expr]) -> Vec<String> {
    if args.len() == 1
        && let Expr::Array(arr) = &args[0]
    {
        return arr.elems.iter().filter_map(expr_as_str).collect();
    }
    args.iter().filter_map(expr_as_str).collect()
}

fn format_field_ref(expr: &Expr) -> String {
    if let Some(s) = expr_as_str(expr) {
        return s;
    }
    quote!(#expr)
        .to_string()
        .replace(" . ", ".")
        .replace(" :: ", "::")
}

fn format_rule_value(expr: &Expr) -> String {
    match expr {
        Expr::Array(arr) => {
            let items: Vec<String> = arr.elems.iter().map(format_rule_value).collect();
            format!("[{}]", items.join(", "))
        }
        _ => quote!(#expr).to_string().replace(" :: ", "::"),
    }
}

fn push_field_comparison(args: &[Expr], verb: &str, out: &mut FieldAttrs) {
    if let Some(first) = args.first() {
        out.rule_notes
            .push(format!("{verb} `{}`", format_field_ref(first)));
    }
}

fn push_string_list_note(args: &[Expr], prefix: &str, out: &mut FieldAttrs) {
    let values = collect_string_args(args);
    if !values.is_empty() {
        out.rule_notes
            .push(format!("{prefix}: {}", values.join(", ")));
    }
}

fn push_conditional_note(args: &[Expr], prefix: &str, out: &mut FieldAttrs) {
    let Some(field) = args.first() else {
        return;
    };
    let field_name = format_field_ref(field);
    if let Some(val) = args.get(1) {
        out.rule_notes.push(format!(
            "{prefix} `{field_name}` is {}",
            format_rule_value(val)
        ));
    } else {
        out.rule_notes.push(format!("{prefix} `{field_name}`"));
    }
}

fn push_ref_suffix_note(args: &[Expr], prefix: &str, suffix: &str, out: &mut FieldAttrs) {
    if let Some(field) = args.first() {
        out.rule_notes
            .push(format!("{prefix} `{}` {suffix}", format_field_ref(field)));
    }
}

fn push_multi_ref_note(args: &[Expr], prefix: &str, suffix: &str, out: &mut FieldAttrs) {
    if args.is_empty() {
        return;
    }
    let refs: Vec<String> = args
        .iter()
        .map(|arg| format!("`{}`", format_field_ref(arg)))
        .collect();
    out.rule_notes
        .push(format!("{prefix} {} {suffix}", refs.join(", ")));
}

fn parse_password_options(tokens: TokenStream, out: &mut FieldAttrs) {
    for part in split_top_level_commas(tokens) {
        let _ = (|input: syn::parse::ParseStream<'_>| -> syn::Result<()> {
            let ident = Ident::parse_any(input)?;
            let key = ident.to_string();
            if input.peek(Token![=]) {
                let _ = input.parse::<Token![=]>()?;
                let expr: Expr = input.parse()?;
                match key.as_str() {
                    "min" => {
                        if let Some(n) = expr_as_u64(&expr) {
                            out.min_length = Some(n);
                        }
                    }
                    "max" => {
                        if let Some(n) = expr_as_u64(&expr) {
                            out.max_length = Some(n);
                        }
                    }
                    _ => {}
                }
            } else {
                match key.as_str() {
                    "letters" => out.rule_notes.push("must contain letters".to_owned()),
                    "mixed_case" => out
                        .rule_notes
                        .push("must contain uppercase and lowercase letters".to_owned()),
                    "numbers" => out.rule_notes.push("must contain numbers".to_owned()),
                    "symbols" => out.rule_notes.push("must contain symbols".to_owned()),
                    _ => {}
                }
            }
            let _ = input.parse::<TokenStream>();
            Ok(())
        })
        .parse2(part);
    }
}

/// Extract literal JSON values from either `one_of(["a", "b"])` (array literal) or `in_list("a", "b")`.
fn collect_list_literals(args: &[Expr], target: &mut Vec<TokenStream>) {
    if args.len() == 1
        && let Expr::Array(arr) = &args[0]
    {
        for elem in &arr.elems {
            if let Some(v) = expr_to_json_tokens(elem) {
                target.push(v);
            }
        }
        return;
    }
    for arg in args {
        if let Some(v) = expr_to_json_tokens(arg) {
            target.push(v);
        }
    }
}

/// Translate Rust regex `\A` / `\z` / `\Z` anchors into ECMA-262 `^` / `$` anchors for OpenAPI /
/// JSON Schema `pattern`, preserving escaped backslashes (`\\A`) and character classes (`[...]`).
fn normalize_regex_anchors(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars().peekable();
    let mut in_char_class = false;

    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                if let Some(&next) = chars.peek() {
                    if !in_char_class && next == 'A' {
                        let _ = chars.next();
                        out.push('^');
                    } else if !in_char_class && (next == 'z' || next == 'Z') {
                        let _ = chars.next();
                        out.push('$');
                    } else {
                        out.push('\\');
                        if let Some(escaped) = chars.next() {
                            out.push(escaped);
                        }
                    }
                } else {
                    out.push('\\');
                }
            }
            '[' => {
                in_char_class = true;
                out.push('[');
            }
            ']' => {
                in_char_class = false;
                out.push(']');
            }
            other => out.push(other),
        }
    }

    out
}

fn expr_as_u64(expr: &Expr) -> Option<u64> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Int(int_lit),
        ..
    }) = expr
    {
        int_lit.base10_parse::<u64>().ok()
    } else {
        None
    }
}

fn expr_as_str(expr: &Expr) -> Option<String> {
    if let Expr::Lit(ExprLit {
        lit: Lit::Str(str_lit),
        ..
    }) = expr
    {
        Some(str_lit.value())
    } else {
        None
    }
}

pub(crate) fn parse_json_value_expr(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<TokenStream> {
    if input.peek(syn::token::Brace) {
        let fork = input.fork();
        let inner;
        braced!(inner in fork);
        let is_json_object = inner.is_empty() || (inner.peek(LitStr) && inner.peek2(Token![:]));
        if is_json_object {
            let content;
            braced!(content in input);
            let ts: TokenStream = content.parse()?;
            return Ok(quote!(
                ::laravel_rust_openapi_doc::__private::serde_json::json!({ #ts })
            ));
        }
    } else if input.peek(syn::token::Bracket) {
        let fork = input.fork();
        let inner;
        bracketed!(inner in fork);
        let inner_ts: TokenStream = inner.parse()?;
        let has_top_level_semi = inner_ts
            .into_iter()
            .any(|tt| matches!(tt, TokenTree::Punct(p) if p.as_char() == ';'));
        if !has_top_level_semi {
            let content;
            bracketed!(content in input);
            let ts: TokenStream = content.parse()?;
            return Ok(quote!(
                ::laravel_rust_openapi_doc::__private::serde_json::json!([ #ts ])
            ));
        }
    }
    let expr: Expr = input.parse()?;
    Ok(expr_to_json_tokens(&expr)
        .unwrap_or_else(|| quote!(::laravel_rust_openapi_doc::__private::serde_json::json!(#expr))))
}

pub(crate) fn expr_to_json_tokens(expr: &Expr) -> Option<TokenStream> {
    match expr {
        Expr::Lit(ExprLit { lit, .. }) => match lit {
            Lit::Str(s) => Some(quote!(
                ::laravel_rust_openapi_doc::__private::serde_json::json!(#s)
            )),
            Lit::Int(i) => {
                if let Ok(v) = i.base10_parse::<i64>() {
                    Some(quote!(
                        ::laravel_rust_openapi_doc::__private::serde_json::json!(#v)
                    ))
                } else {
                    i.base10_parse::<u64>().ok().map(|v| {
                        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!(#v))
                    })
                }
            }
            Lit::Float(f) => f
                .base10_parse::<f64>()
                .ok()
                .map(|v| quote!(::laravel_rust_openapi_doc::__private::serde_json::json!(#v))),
            Lit::Bool(b) => Some(quote!(
                ::laravel_rust_openapi_doc::__private::serde_json::json!(#b)
            )),
            _ => None,
        },
        Expr::Unary(u) if matches!(u.op, syn::UnOp::Neg(_)) => {
            if let Expr::Lit(ExprLit { lit, .. }) = &*u.expr {
                match lit {
                    Lit::Int(i) => i.base10_parse::<i64>().ok().map(|v| {
                        let neg = -v;
                        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!(#neg))
                    }),
                    Lit::Float(f) => f.base10_parse::<f64>().ok().map(|v| {
                        let neg = -v;
                        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!(#neg))
                    }),
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_encoding_attr(meta: &ParseNestedMeta<'_>, enc: &mut FieldEncodingAttr) -> syn::Result<()> {
    meta.parse_nested_meta(|nested| {
        if nested.path.is_ident("content_type") {
            let s: syn::LitStr = nested.value()?.parse()?;
            enc.content_type = Some(s.value());
        } else if nested.path.is_ident("style") {
            let s: syn::LitStr = nested.value()?.parse()?;
            let variant = match s.value().as_str() {
                "form" => "Form",
                "spaceDelimited" | "space_delimited" => "SpaceDelimited",
                "pipeDelimited" | "pipe_delimited" => "PipeDelimited",
                "deepObject" | "deep_object" => "DeepObject",
                other => {
                    return Err(syn::Error::new_spanned(
                        s,
                        format!(
                            "unsupported `encoding(style = \"{other}\")` (expected one of form, spaceDelimited, pipeDelimited, deepObject)"
                        ),
                    ));
                }
            };
            enc.style = Some(variant);
        } else if nested.path.is_ident("explode") {
            let b: syn::LitBool = nested.value()?.parse()?;
            enc.explode = Some(b.value);
        } else if nested.path.is_ident("allow_reserved") {
            let b: syn::LitBool = nested.value()?.parse()?;
            enc.allow_reserved = Some(b.value);
        } else if nested.path.is_ident("header") {
            let mut name: Option<String> = None;
            let mut description: Option<String> = None;
            let mut schema: Option<syn::Type> = None;
            nested.parse_nested_meta(|hdr| {
                if hdr.path.is_ident("name") {
                    let s: syn::LitStr = hdr.value()?.parse()?;
                    name = Some(s.value());
                } else if hdr.path.is_ident("description") {
                    let s: syn::LitStr = hdr.value()?.parse()?;
                    description = Some(s.value());
                } else if hdr.path.is_ident("schema") {
                    let ty: syn::Type = hdr.value()?.parse()?;
                    schema = Some(ty);
                } else {
                    return Err(hdr.error(
                        "unsupported `encoding(header(...))` option (expected `name`, `description`, or `schema`)",
                    ));
                }
                Ok(())
            })?;
            let name = name.ok_or_else(|| {
                nested.error("`encoding(header(...))` requires `name = \"...\"`")
            })?;
            enc.headers.push(FieldEncodingHeaderAttr {
                name,
                description,
                schema,
            });
        } else {
            return Err(nested.error(
                "unsupported `#[openapi(encoding(...))]` option (expected `content_type`, `style`, `explode`, `allow_reserved`, or `header(...)`)",
            ));
        }
        Ok(())
    })
}

fn skip_meta_value(meta: &ParseNestedMeta<'_>) {
    if meta.input.peek(Token![=]) {
        let _ = meta
            .value()
            .and_then(syn::parse::ParseBuffer::parse::<Expr>);
    } else if meta.input.peek(syn::token::Paren) {
        let _ = meta.parse_nested_meta(|_| Ok(()));
    }
}

fn parse_container_validate_attr(attr: &Attribute, out: &mut ContainerAttrs) {
    let Meta::List(list) = &attr.meta else {
        return;
    };
    for entry_tokens in split_top_level_commas(list.tokens.clone()) {
        let _ = (|input: syn::parse::ParseStream<'_>| -> syn::Result<()> {
            if !input.peek(Ident::peek_any) {
                return Ok(());
            }
            let ident = input.call(Ident::parse_any)?;
            match ident.to_string().as_str() {
                "authenticated" if input.is_empty() => {
                    out.validate_authenticated = true;
                }
                "authorize" if input.peek(syn::token::Paren) => {
                    out.validate_authorize = true;
                }
                _ => {}
            }
            let _ = input.parse::<TokenStream>();
            Ok(())
        })
        .parse2(entry_tokens);
    }
}

pub(crate) fn parse_bool_flag_or_eq(input: syn::parse::ParseStream<'_>) -> syn::Result<bool> {
    if input.peek(Token![=]) {
        input.parse::<Token![=]>()?;
        let lit: syn::LitBool = input.parse()?;
        Ok(lit.value)
    } else {
        Ok(true)
    }
}

pub(crate) fn parse_json_array_items(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<Vec<TokenStream>> {
    let content;
    bracketed!(content in input);
    let mut items = Vec::new();
    while !content.is_empty() {
        items.push(parse_json_value_expr(&content)?);
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }
    Ok(items)
}

pub(crate) fn parse_external_docs_stream(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<ExternalDocsAttr> {
    let mut url: Option<String> = None;
    let mut description: Option<String> = None;
    let mut extensions: Vec<(String, TokenStream)> = Vec::new();

    while !input.is_empty() {
        let key: Ident = input.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "url" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                url = Some(s.value());
            }
            "description" => {
                input.parse::<Token![=]>()?;
                let s: LitStr = input.parse()?;
                description = Some(s.value());
            }
            "extension" => {
                let inner;
                syn::parenthesized!(inner in input);
                extensions.push(parse_extension_stream(&inner)?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `external_docs(...)` option `{other}` (expected `url`, `description`, or `extension(...)`)"
                    ),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let url = url.ok_or_else(|| input.error("`external_docs(...)` requires `url = \"...\"`"))?;
    Ok(ExternalDocsAttr {
        url,
        description,
        extensions,
    })
}

fn parse_external_docs_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<ExternalDocsAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    parse_external_docs_stream(&content)
}

pub(crate) fn parse_extension_stream(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<(String, TokenStream)> {
    let mut key_name: Option<String> = None;
    let mut value: Option<TokenStream> = None;

    while !input.is_empty() {
        let ident: Ident = input.call(Ident::parse_any)?;
        input.parse::<Token![=]>()?;
        match ident.to_string().as_str() {
            "key" | "name" => {
                let s: LitStr = input.parse()?;
                key_name = Some(s.value());
            }
            "value" => {
                value = Some(parse_json_value_expr(input)?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    ident,
                    format!(
                        "unsupported `extension(...)` option `{other}` (expected `key` / `name` and `value`)"
                    ),
                ));
            }
        }
        if input.peek(Token![,]) {
            input.parse::<Token![,]>()?;
        }
    }

    let key = key_name.ok_or_else(|| input.error("`extension(...)` requires `key = \"x-...\"`"))?;
    let val = value.ok_or_else(|| input.error("`extension(...)` requires `value = ...`"))?;
    Ok((key, val))
}

fn parse_extension_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<(String, TokenStream)> {
    let content;
    syn::parenthesized!(content in meta.input);
    parse_extension_stream(&content)
}

fn parse_xml_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<XmlAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut xml = XmlAttr::default();

    while !content.is_empty() {
        let key: Ident = content.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "name" => {
                content.parse::<Token![=]>()?;
                let s: LitStr = content.parse()?;
                xml.name = Some(s.value());
            }
            "namespace" => {
                content.parse::<Token![=]>()?;
                let s: LitStr = content.parse()?;
                xml.namespace = Some(s.value());
            }
            "prefix" => {
                content.parse::<Token![=]>()?;
                let s: LitStr = content.parse()?;
                xml.prefix = Some(s.value());
            }
            "attribute" => {
                xml.attribute = Some(parse_bool_flag_or_eq(&content)?);
            }
            "wrapped" => {
                xml.wrapped = Some(parse_bool_flag_or_eq(&content)?);
            }
            "extension" => {
                let inner;
                syn::parenthesized!(inner in content);
                xml.extensions.push(parse_extension_stream(&inner)?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `xml(...)` option `{other}` (expected `name`, `namespace`, `prefix`, `attribute`, `wrapped`, or `extension(...)`)"
                    ),
                ));
            }
        }
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }

    Ok(xml)
}

fn parse_discriminator_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<DiscriminatorAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut property_name: Option<String> = None;
    let mut mappings: Vec<(String, DiscriminatorMappingTarget)> = Vec::new();
    let mut extensions: Vec<(String, TokenStream)> = Vec::new();

    while !content.is_empty() {
        let key: Ident = content.call(Ident::parse_any)?;
        match key.to_string().as_str() {
            "property_name" => {
                content.parse::<Token![=]>()?;
                let s: LitStr = content.parse()?;
                property_name = Some(s.value());
            }
            "mapping" => {
                let inner;
                syn::parenthesized!(inner in content);
                while !inner.is_empty() {
                    let map_key: LitStr = inner.parse()?;
                    inner.parse::<Token![=]>()?;
                    let target = if inner.peek(LitStr) {
                        let s: LitStr = inner.parse()?;
                        DiscriminatorMappingTarget::RefString(s.value())
                    } else {
                        let ty: syn::Type = inner.parse()?;
                        DiscriminatorMappingTarget::SchemaType(Box::new(ty))
                    };
                    mappings.push((map_key.value(), target));
                    if inner.peek(Token![,]) {
                        inner.parse::<Token![,]>()?;
                    }
                }
            }
            "extension" => {
                let inner;
                syn::parenthesized!(inner in content);
                extensions.push(parse_extension_stream(&inner)?);
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `discriminator(...)` option `{other}` (expected `property_name`, `mapping(...)`, or `extension(...)`)"
                    ),
                ));
            }
        }
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }

    let property_name = property_name
        .ok_or_else(|| content.error("`discriminator(...)` requires `property_name = \"...\"`"))?;

    Ok(DiscriminatorAttr {
        property_name,
        mappings,
        extensions,
    })
}

fn parse_additional_properties_value(
    input: syn::parse::ParseStream<'_>,
) -> syn::Result<AdditionalPropertiesAttr> {
    if input.peek(syn::LitBool) {
        let b: syn::LitBool = input.parse()?;
        Ok(AdditionalPropertiesAttr::Bool(b.value))
    } else {
        let ty: syn::Type = input.parse()?;
        Ok(AdditionalPropertiesAttr::SchemaType(Box::new(ty)))
    }
}

fn parse_pattern_property_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<PatternPropertyAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut pattern: Option<String> = None;
    let mut schema: Option<Box<syn::Type>> = None;

    while !content.is_empty() {
        let key: Ident = content.call(Ident::parse_any)?;
        content.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "pattern" => {
                let s: LitStr = content.parse()?;
                pattern = Some(normalize_regex_anchors(&s.value()));
            }
            "schema" => {
                let ty: syn::Type = content.parse()?;
                schema = Some(Box::new(ty));
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `pattern_property(...)` option `{other}` (expected `pattern` and `schema`)"
                    ),
                ));
            }
        }
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }

    let pattern = pattern
        .ok_or_else(|| content.error("`pattern_property(...)` requires `pattern = \"...\"`"))?;
    let schema =
        schema.ok_or_else(|| content.error("`pattern_property(...)` requires `schema = Type`"))?;
    Ok(PatternPropertyAttr { pattern, schema })
}

fn parse_dependent_required_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<DependentRequiredAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut field: Option<String> = None;
    let mut requires: Vec<String> = Vec::new();

    while !content.is_empty() {
        let key: Ident = content.call(Ident::parse_any)?;
        content.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "field" | "property" => {
                let s: LitStr = content.parse()?;
                field = Some(s.value());
            }
            "requires" | "required" => {
                let inner;
                bracketed!(inner in content);
                let list = Punctuated::<LitStr, Token![,]>::parse_terminated(&inner)?;
                requires.extend(list.into_iter().map(|s| s.value()));
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `dependent_required(...)` option `{other}` (expected `field` and `requires = [...]`)"
                    ),
                ));
            }
        }
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }

    let field = field
        .ok_or_else(|| content.error("`dependent_required(...)` requires `field = \"...\"`"))?;
    Ok(DependentRequiredAttr { field, requires })
}

fn parse_dependent_schema_meta(meta: &ParseNestedMeta<'_>) -> syn::Result<DependentSchemaAttr> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut field: Option<String> = None;
    let mut schema: Option<Box<syn::Type>> = None;

    while !content.is_empty() {
        let key: Ident = content.call(Ident::parse_any)?;
        content.parse::<Token![=]>()?;
        match key.to_string().as_str() {
            "field" | "property" => {
                let s: LitStr = content.parse()?;
                field = Some(s.value());
            }
            "schema" => {
                let ty: syn::Type = content.parse()?;
                schema = Some(Box::new(ty));
            }
            other => {
                return Err(syn::Error::new_spanned(
                    key,
                    format!(
                        "unsupported `dependent_schema(...)` option `{other}` (expected `field` and `schema`)"
                    ),
                ));
            }
        }
        if content.peek(Token![,]) {
            content.parse::<Token![,]>()?;
        }
    }

    let field =
        field.ok_or_else(|| content.error("`dependent_schema(...)` requires `field = \"...\"`"))?;
    let schema =
        schema.ok_or_else(|| content.error("`dependent_schema(...)` requires `schema = Type`"))?;
    Ok(DependentSchemaAttr { field, schema })
}
