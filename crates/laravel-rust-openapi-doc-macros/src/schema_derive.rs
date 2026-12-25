//! Expansion for `#[derive(OpenApiSchema)]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{
    Data, DeriveInput, Fields, GenericParam, Generics, Ident, Type, WhereClause, parse_quote,
};

use crate::attrs::{
    AdditionalPropertiesAttr, ContainerAttrs, DiscriminatorAttr, DiscriminatorMappingTarget,
    ExternalDocsAttr, FieldAttrs, VariantAttrs, XmlAttr, extract_doc_comment,
};

pub(crate) fn expand(input: &DeriveInput) -> syn::Result<TokenStream> {
    let container = ContainerAttrs::parse(&input.attrs)?;
    let doc_comment = container
        .openapi_description
        .clone()
        .or_else(|| extract_doc_comment(&input.attrs));

    let ident = &input.ident;
    let generics = add_schema_bounds(&input.generics);
    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();

    let base_name = container
        .openapi_name
        .clone()
        .or_else(|| container.serde_rename.clone())
        .unwrap_or_else(|| ident.to_string());

    let schema_name_fn = if container.openapi_inline || container.serde_transparent {
        quote! {
            fn schema_name() -> ::core::option::Option<::std::string::String> {
                ::core::option::Option::None
            }
        }
    } else if input.generics.type_params().next().is_some() {
        let type_param_names: Vec<TokenStream> = input
            .generics
            .type_params()
            .map(|tp| {
                let id = &tp.ident;
                quote! {
                    <#id as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_name()
                        .unwrap_or_else(|| {
                            ::core::any::type_name::<#id>()
                                .rsplit("::")
                                .next()
                                .unwrap_or("T")
                                .to_owned()
                        })
                }
            })
            .collect();
        quote! {
            fn schema_name() -> ::core::option::Option<::std::string::String> {
                let mut name = ::std::string::String::from(#base_name);
                #(
                    name.push('_');
                    name.push_str(&#type_param_names);
                )*
                ::core::option::Option::Some(name)
            }
        }
    } else {
        quote! {
            fn schema_name() -> ::core::option::Option<::std::string::String> {
                ::core::option::Option::Some(::std::string::String::from(#base_name))
            }
        }
    };

    match &input.data {
        Data::Struct(data) => expand_struct(
            ident,
            &input.generics,
            &impl_generics,
            &ty_generics,
            where_clause,
            &schema_name_fn,
            &container,
            doc_comment.as_deref(),
            &data.fields,
        ),
        Data::Enum(data) => expand_enum(
            ident,
            &impl_generics,
            &ty_generics,
            where_clause,
            &schema_name_fn,
            &container,
            doc_comment.as_deref(),
            &data.variants,
        ),
        Data::Union(_) => Err(syn::Error::new_spanned(
            ident,
            "`#[derive(OpenApiSchema)]` does not support unions",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_struct(
    ident: &Ident,
    raw_generics: &Generics,
    impl_generics: &syn::ImplGenerics<'_>,
    ty_generics: &syn::TypeGenerics<'_>,
    where_clause: Option<&WhereClause>,
    schema_name_fn: &TokenStream,
    container: &ContainerAttrs,
    doc_comment: Option<&str>,
    fields: &Fields,
) -> syn::Result<TokenStream> {
    let auth_consts = {
        let req_auth = container.validate_authenticated.then(|| {
            quote!(
                const REQUIRES_AUTH: bool = true;
            )
        });
        let req_authz = container.validate_authorize.then(|| {
            quote!(
                const REQUIRES_AUTHORIZATION: bool = true;
            )
        });
        quote! {
            #req_auth
            #req_authz
        }
    };

    match fields {
        Fields::Named(named) => {
            let mut prop_stmts = Vec::new();
            let mut flatten_stmts = Vec::new();
            let mut file_checks = Vec::new();
            let mut field_schema_arms = Vec::new();
            let mut encoding_stmts = Vec::new();
            let mut flatten_encoding_stmts = Vec::new();
            let mut query_req_arms = Vec::new();
            let mut flatten_query_req_stmts = Vec::new();

            let is_route_model = container.openapi_model || is_laravel_model_struct(named);

            for field in &named.named {
                let fa = FieldAttrs::parse(&field.attrs)?;
                if fa.serde_skip || fa.openapi_skip {
                    continue;
                }
                let field_ident = field.ident.as_ref().expect("named field");
                let raw_name = field_ident.to_string();
                let raw_name = raw_name.strip_prefix("r#").unwrap_or(&raw_name);
                let field_ty = &field.ty;

                file_checks.push(quote!(<#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::has_file_uploads()));

                if fa.serde_flatten {
                    flatten_stmts.push(quote! {
                        let __flattened = <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema(registry);
                        if let ::core::option::Option::Some(__obj) = __flattened.as_object() {
                            if let ::core::option::Option::Some(__props) = __obj.get("properties").and_then(|v| v.as_object()) {
                                for (__k, __v) in __props {
                                    __properties.insert(__k.clone(), __v.clone());
                                }
                            }
                            if let ::core::option::Option::Some(__reqs) = __obj.get("required").and_then(|v| v.as_array()) {
                                for __r in __reqs {
                                    if let ::core::option::Option::Some(__s) = __r.as_str() {
                                        if !__required.iter().any(|x| x == __s) {
                                            __required.push(__s.to_owned());
                                        }
                                    }
                                }
                            }
                        }
                    });
                    flatten_encoding_stmts.push(quote! {
                        for (__k, __v) in <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::property_encodings(registry) {
                            __encodings.entry(__k).or_insert(__v);
                        }
                    });
                    flatten_query_req_stmts.push(quote! {
                        for __fp in <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::as_parameters(registry, location) {
                            if let ::core::option::Option::Some(__p) = __params.iter_mut().find(|p| p.name == __fp.name) {
                                __p.required = __fp.required;
                            }
                        }
                    });
                    continue;
                }

                let wire_name = fa
                    .serde_rename
                    .clone()
                    .unwrap_or_else(|| container.serde_rename_all.apply_field(raw_name));

                if let Some(encoding_stmt) = build_field_encoding_stmt(&wire_name, &fa) {
                    encoding_stmts.push(encoding_stmt);
                }

                if wire_name == raw_name {
                    field_schema_arms.push(quote! {
                        #raw_name => ::core::option::Option::Some(
                            <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry)
                        ),
                    });
                } else {
                    field_schema_arms.push(quote! {
                        #raw_name | #wire_name => ::core::option::Option::Some(
                            <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry)
                        ),
                    });
                }

                let field_doc = fa
                    .openapi_description
                    .clone()
                    .or_else(|| extract_doc_comment(&field.attrs));

                let constraints_expr = build_constraints_expr(&fa, field_doc.as_deref());

                let required_expr = build_field_required_expr(container, &fa, field_ty);
                let query_required_expr = build_query_field_required_expr(container, &fa, field_ty);
                query_req_arms.push(quote! {
                    #wire_name => __p.required = #query_required_expr,
                });
                let strip_null_stmt =
                    build_strip_null_stmt(&fa, field_ty, &format_ident!("__base"));

                let confirmation_stmt = if fa.validate_confirmed {
                    let confirm_name = format!("{wire_name}_confirmation");
                    let confirm_format = if fa.format.as_deref() == Some("password")
                        || type_ends_with(field_ty, "Password")
                    {
                        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
                            "type": "string",
                            "format": "password",
                            "description": concat!("Confirmation for `", #wire_name, "`.")
                        }))
                    } else {
                        quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({
                            "type": "string",
                            "description": concat!("Confirmation for `", #wire_name, "`.")
                        }))
                    };
                    quote! {
                        __properties.insert(::std::string::String::from(#confirm_name), #confirm_format);
                        if #required_expr {
                            __required.push(::std::string::String::from(#confirm_name));
                        }
                    }
                } else {
                    quote!()
                };

                let extra_base = fa.serde_rename.as_deref().unwrap_or(raw_name);
                let extra_props_stmt = if fa.serde_rename.is_none()
                    && let Some(rename_rule_str) = container.serde_rename_all.as_str()
                {
                    quote! {
                        for (__extra_k, __extra_v) in <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::extra_object_properties(#extra_base, registry) {
                            let __renamed_k = ::laravel_rust_openapi_doc::__private::apply_rename_all(&__extra_k, #rename_rule_str);
                            __properties.entry(__renamed_k).or_insert(__extra_v);
                        }
                    }
                } else {
                    quote! {
                        for (__extra_k, __extra_v) in <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::extra_object_properties(#extra_base, registry) {
                            __properties.entry(__extra_k).or_insert(__extra_v);
                        }
                    }
                };

                prop_stmts.push(quote! {
                    {
                        let __base = <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                        #strip_null_stmt
                        let __constraints = #constraints_expr;
                        let __field_schema = __constraints.apply(__base);
                        __properties.insert(::std::string::String::from(#wire_name), __field_schema);
                        if #required_expr {
                            __required.push(::std::string::String::from(#wire_name));
                        }
                        #extra_props_stmt
                        #confirmation_stmt
                    }
                });
            }

            let container_extra = build_container_constraints_expr(container, doc_comment, true);

            let has_files_body = if file_checks.is_empty() {
                quote!(false)
            } else {
                quote!(#(#file_checks)||*)
            };

            let property_encodings_fn =
                (!encoding_stmts.is_empty() || !flatten_encoding_stmts.is_empty()).then(|| {
                    quote! {
                        fn property_encodings(
                            registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                        ) -> ::laravel_rust_openapi_doc::__private::IndexMap<
                            ::std::string::String,
                            ::laravel_rust_openapi_doc::spec::EncodingSpec,
                        > {
                            let _ = registry;
                            let mut __encodings = ::laravel_rust_openapi_doc::__private::IndexMap::new();
                            #(#encoding_stmts)*
                            #(#flatten_encoding_stmts)*
                            __encodings
                        }
                    }
                });

            let as_parameters_fn = (!query_req_arms.is_empty()
                || !flatten_query_req_stmts.is_empty())
            .then(|| {
                let direct_loop = (!query_req_arms.is_empty()).then(|| {
                    quote! {
                        for __p in &mut __params {
                            match __p.name.as_str() {
                                #(#query_req_arms)*
                                _ => {}
                            }
                        }
                    }
                });
                quote! {
                    fn as_parameters(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                        location: ::laravel_rust_openapi_doc::spec::ParameterLocation,
                    ) -> ::std::vec::Vec<::laravel_rust_openapi_doc::spec::ParameterSpec> {
                        let __schema = Self::schema(registry);
                        let mut __params =
                            ::laravel_rust_openapi_doc::schema::parameters_from_object_schema(
                                &__schema,
                                location,
                            );
                        if location == ::laravel_rust_openapi_doc::spec::ParameterLocation::Query {
                            #direct_loop
                            #(#flatten_query_req_stmts)*
                        }
                        __params
                    }
                }
            });

            let schema_impl = quote! {
                impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                    #auth_consts
                    #schema_name_fn

                    fn has_file_uploads() -> bool {
                        #has_files_body
                    }

                    #property_encodings_fn
                    #as_parameters_fn

                    fn schema(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                        let mut __properties = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                        let mut __required: ::std::vec::Vec<::std::string::String> = ::std::vec::Vec::new();

                        #(#prop_stmts)*
                        #(#flatten_stmts)*

                        let mut __root = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                        __root.insert(
                            ::std::string::String::from("type"),
                            ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from("object")),
                        );
                        __root.insert(
                            ::std::string::String::from("properties"),
                            ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__properties),
                        );
                        if !__required.is_empty() {
                            __root.insert(
                                ::std::string::String::from("required"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::Array(
                                    __required
                                        .into_iter()
                                        .map(::laravel_rust_openapi_doc::__private::serde_json::Value::String)
                                        .collect(),
                                ),
                            );
                        }
                        let __schema = ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__root);
                        let __container_constraints = #container_extra;
                        __container_constraints.apply(__schema)
                    }

                    fn as_positional_path_schemas(
                        _registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::core::option::Option<::std::vec::Vec<(::laravel_rust_openapi_doc::__private::serde_json::Value, bool)>> {
                        ::core::option::Option::None
                    }

                    fn field_schema(
                        field_name: &str,
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::core::option::Option<::laravel_rust_openapi_doc::__private::serde_json::Value> {
                        let _ = registry;
                        match field_name {
                            #(#field_schema_arms)*
                            _ => ::core::option::Option::None,
                        }
                    }
                }
            };

            let field_lookup_submit = raw_generics.params.is_empty().then(|| {
                quote! {
                    ::laravel_rust_openapi_doc::__private::inventory::submit! {
                        ::laravel_rust_openapi_doc::registry::ModelFieldLookup {
                            type_id: || ::core::any::TypeId::of::<#ident>(),
                            field_schema: <#ident as ::laravel_rust_openapi_doc::OpenApiSchema>::field_schema,
                        }
                    }
                }
            });

            let route_model_input_impl = is_route_model.then(|| {
                let mut input_where = where_clause.cloned().unwrap_or_else(|| parse_quote!(where));
                input_where
                    .predicates
                    .push(parse_quote!(Self: ::laravel_rust_openapi_doc::__private::RouteModel));
                input_where.predicates.push(parse_quote!(
                    <Self as ::laravel_rust_openapi_doc::__private::RouteModel>::Key:
                        ::laravel_rust_openapi_doc::OpenApiSchema
                ));
                quote! {
                    impl #impl_generics ::laravel_rust_openapi_doc::OpenApiInput for #ident #ty_generics #input_where {
                        fn describe(
                            op: &mut ::laravel_rust_openapi_doc::OperationDraft,
                            registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                        ) {
                            op.route_model_with_fields::<Self>(registry);
                        }
                    }
                }
            });

            Ok(quote! {
                #schema_impl
                #field_lookup_submit
                #route_model_input_impl
            })
        }
        Fields::Unnamed(unnamed) if unnamed.unnamed.len() == 1 => {
            let inner = &unnamed.unnamed[0];
            let inner_ty = &inner.ty;
            let fa = FieldAttrs::parse(&inner.attrs)?;
            let doc = doc_comment
                .map(str::to_owned)
                .or_else(|| fa.openapi_description.clone())
                .or_else(|| extract_doc_comment(&inner.attrs));
            let constraints = build_constraints_expr(&fa, doc.as_deref());
            let container_extra = build_container_constraints_expr(container, None, false);

            Ok(quote! {
                impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                    const IS_NULLABLE: bool = <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_NULLABLE;
                    const IS_OPTIONAL_FIELD: bool = <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OPTIONAL_FIELD;
                    const IS_OMISSIBLE: bool = <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OMISSIBLE;
                    const IS_FILE_UPLOAD: bool = <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_FILE_UPLOAD;
                    #auth_consts

                    #schema_name_fn

                    fn has_file_uploads() -> bool {
                        <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::has_file_uploads()
                    }

                    fn property_encodings(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::IndexMap<
                        ::std::string::String,
                        ::laravel_rust_openapi_doc::spec::EncodingSpec,
                    > {
                        <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::property_encodings(registry)
                    }

                    fn schema(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                        let __inner = <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                        let __constraints = #constraints;
                        let __schema = __constraints.apply(__inner);
                        let __container_constraints = #container_extra;
                        __container_constraints.apply(__schema)
                    }

                    fn as_parameters(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                        location: ::laravel_rust_openapi_doc::spec::ParameterLocation,
                    ) -> ::std::vec::Vec<::laravel_rust_openapi_doc::spec::ParameterSpec> {
                        <#inner_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::as_parameters(registry, location)
                    }
                }
            })
        }
        Fields::Unnamed(unnamed) => {
            let mut item_exprs = Vec::new();
            for field in &unnamed.unnamed {
                let ty = &field.ty;
                let fa = FieldAttrs::parse(&field.attrs)?;
                let field_doc = fa
                    .openapi_description
                    .clone()
                    .or_else(|| extract_doc_comment(&field.attrs));
                let constraints = build_constraints_expr(&fa, field_doc.as_deref());
                item_exprs.push(quote! {
                    {
                        let __item = <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                        let __constraints = #constraints;
                        __constraints.apply(__item)
                    }
                });
            }
            let len = item_exprs.len();
            let container_extra = build_container_constraints_expr(container, doc_comment, false);
            Ok(quote! {
                impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                    #auth_consts
                    #schema_name_fn

                    fn schema(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                        let __prefix_items = ::std::vec![#(#item_exprs),*];
                        let __schema = ::laravel_rust_openapi_doc::__private::serde_json::json!({
                            "type": "array",
                            "prefixItems": __prefix_items,
                            "minItems": #len,
                            "maxItems": #len
                        });
                        let __container_constraints = #container_extra;
                        __container_constraints.apply(__schema)
                    }
                }
            })
        }
        Fields::Unit => {
            let container_extra = build_container_constraints_expr(container, doc_comment, false);
            Ok(quote! {
                impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                    #auth_consts
                    #schema_name_fn

                    fn schema(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                        let _ = registry;
                        let __schema = ::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "null" });
                        let __container_constraints = #container_extra;
                        __container_constraints.apply(__schema)
                    }
                }
            })
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn expand_enum(
    ident: &Ident,
    impl_generics: &syn::ImplGenerics<'_>,
    ty_generics: &syn::TypeGenerics<'_>,
    where_clause: Option<&WhereClause>,
    schema_name_fn: &TokenStream,
    container: &ContainerAttrs,
    doc_comment: Option<&str>,
    variants: &syn::punctuated::Punctuated<syn::Variant, syn::Token![,]>,
) -> syn::Result<TokenStream> {
    let mut active_variants = Vec::new();
    for variant in variants {
        let va = VariantAttrs::parse(&variant.attrs)?;
        if va.serde_skip || va.openapi_skip {
            continue;
        }
        active_variants.push((variant, va));
    }

    let all_unit = active_variants
        .iter()
        .all(|(v, _)| matches!(v.fields, Fields::Unit));

    let container_extra = build_container_constraints_expr(container, doc_comment, false);

    if all_unit && !container.serde_untagged && container.serde_tag.is_none() {
        let variant_entries: Vec<(String, Option<String>, bool)> = active_variants
            .iter()
            .map(|(v, va)| {
                let wire_name = va.serde_rename.clone().unwrap_or_else(|| {
                    container
                        .serde_rename_all
                        .apply_variant(&v.ident.to_string())
                });
                let variant_doc = va
                    .openapi_description
                    .clone()
                    .or_else(|| extract_doc_comment(&v.attrs));
                (wire_name, variant_doc, va.openapi_deprecated)
            })
            .collect();

        let has_variant_meta = variant_entries
            .iter()
            .any(|(_, doc, dep)| doc.is_some() || *dep);

        if has_variant_meta {
            let branches: Vec<TokenStream> = variant_entries
                .into_iter()
                .map(|(wire_name, variant_doc, deprecated)| {
                    let insert_desc = variant_doc.map(|desc| {
                        quote! {
                            __branch.insert(
                                ::std::string::String::from("description"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from(#desc)),
                            );
                        }
                    });
                    let insert_dep = deprecated.then(|| {
                        quote! {
                            __branch.insert(
                                ::std::string::String::from("deprecated"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::Bool(true),
                            );
                        }
                    });
                    quote! {
                        {
                            let mut __branch = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                            __branch.insert(
                                ::std::string::String::from("type"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from("string")),
                            );
                            __branch.insert(
                                ::std::string::String::from("const"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from(#wire_name)),
                            );
                            #insert_desc
                            #insert_dep
                            ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__branch)
                        }
                    }
                })
                .collect();

            return Ok(quote! {
                impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                    #schema_name_fn

                    fn schema(
                        registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                    ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                        let _ = registry;
                        let mut __root = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                        __root.insert(
                            ::std::string::String::from("oneOf"),
                            ::laravel_rust_openapi_doc::__private::serde_json::Value::Array(::std::vec![#(#branches),*]),
                        );
                        let __schema = ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__root);
                        let __container_constraints = #container_extra;
                        __container_constraints.apply(__schema)
                    }
                }
            });
        }

        let wire_names: Vec<String> = variant_entries.into_iter().map(|(w, _, _)| w).collect();

        return Ok(quote! {
            impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
                #schema_name_fn

                fn schema(
                    registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
                ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                    let _ = registry;
                    let mut __root = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                    __root.insert(
                        ::std::string::String::from("type"),
                        ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from("string")),
                    );
                    __root.insert(
                        ::std::string::String::from("enum"),
                        ::laravel_rust_openapi_doc::__private::serde_json::json!([#(#wire_names),*]),
                    );
                    let __schema = ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__root);
                    let __container_constraints = #container_extra;
                    __container_constraints.apply(__schema)
                }
            }
        });
    }

    let tracks_discriminator_mapping = !container.serde_untagged
        && container.serde_tag.is_some()
        && container.serde_content.is_none()
        && active_variants
            .iter()
            .any(|(v, _)| matches!(&v.fields, Fields::Unnamed(u) if u.unnamed.len() == 1));

    let mut variant_schemas = Vec::new();
    for (variant, va) in &active_variants {
        let wire_name = va.serde_rename.clone().unwrap_or_else(|| {
            container
                .serde_rename_all
                .apply_variant(&variant.ident.to_string())
        });
        let is_newtype = matches!(&variant.fields, Fields::Unnamed(u) if u.unnamed.len() == 1);

        let payload_expr = match &variant.fields {
            Fields::Unit => None,
            Fields::Unnamed(u) if u.unnamed.len() == 1 => {
                let inner = &u.unnamed[0];
                let ty = &inner.ty;
                let fa = FieldAttrs::parse(&inner.attrs)?;
                let field_doc = fa
                    .openapi_description
                    .clone()
                    .or_else(|| extract_doc_comment(&inner.attrs));
                let constraints = build_constraints_expr(&fa, field_doc.as_deref());
                Some(quote! {
                    {
                        let __inner = <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                        let __constraints = #constraints;
                        __constraints.apply(__inner)
                    }
                })
            }
            Fields::Unnamed(u) => {
                let mut item_exprs = Vec::new();
                for f in &u.unnamed {
                    let ty = &f.ty;
                    let fa = FieldAttrs::parse(&f.attrs)?;
                    let field_doc = fa
                        .openapi_description
                        .clone()
                        .or_else(|| extract_doc_comment(&f.attrs));
                    let constraints = build_constraints_expr(&fa, field_doc.as_deref());
                    item_exprs.push(quote! {
                        {
                            let __item = <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                            let __constraints = #constraints;
                            __constraints.apply(__item)
                        }
                    });
                }
                let len = item_exprs.len();
                Some(quote! {
                    {
                        let __prefix_items = ::std::vec![#(#item_exprs),*];
                        ::laravel_rust_openapi_doc::__private::serde_json::json!({
                            "type": "array",
                            "prefixItems": __prefix_items,
                            "minItems": #len,
                            "maxItems": #len
                        })
                    }
                })
            }
            Fields::Named(named) => {
                let mut entries = Vec::new();
                for f in &named.named {
                    let fa = FieldAttrs::parse(&f.attrs)?;
                    if fa.serde_skip || fa.openapi_skip {
                        continue;
                    }
                    let f_ident = f.ident.as_ref().expect("named variant field");
                    let raw_name = f_ident.to_string();
                    let raw_name = raw_name.strip_prefix("r#").unwrap_or(&raw_name);
                    let fname = fa
                        .serde_rename
                        .clone()
                        .unwrap_or_else(|| raw_name.to_owned());
                    let fty = &f.ty;
                    let field_doc = fa
                        .openapi_description
                        .clone()
                        .or_else(|| extract_doc_comment(&f.attrs));
                    let constraints = build_constraints_expr(&fa, field_doc.as_deref());
                    let req = build_field_required_expr(container, &fa, fty);
                    let strip_null_stmt =
                        build_strip_null_stmt(&fa, fty, &format_ident!("__fschema"));
                    entries.push(quote! {
                        {
                            let __fschema = <#fty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                            #strip_null_stmt
                            let __fconstraints = #constraints;
                            __vprops.insert(
                                ::std::string::String::from(#fname),
                                __fconstraints.apply(__fschema),
                            );
                        }
                        if #req {
                            __vreq.push(::std::string::String::from(#fname));
                        }
                    });
                }
                let deny_unknown = (container.serde_deny_unknown_fields || va.serde_deny_unknown_fields).then(|| {
                        quote! {
                            __vobj.insert(
                                ::std::string::String::from("additionalProperties"),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::Bool(false),
                            );
                        }
                    });
                Some(quote! {
                    {
                        let mut __vprops = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                        let mut __vreq: ::std::vec::Vec<::std::string::String> = ::std::vec::Vec::new();
                        #(#entries)*
                        let mut __vobj = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                        __vobj.insert(::std::string::String::from("type"), ::laravel_rust_openapi_doc::__private::serde_json::json!("object"));
                        __vobj.insert(::std::string::String::from("properties"), ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__vprops));
                        if !__vreq.is_empty() {
                            __vobj.insert(::std::string::String::from("required"), ::laravel_rust_openapi_doc::__private::serde_json::json!(__vreq));
                        }
                        #deny_unknown
                        ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__vobj)
                    }
                })
            }
        };

        let variant_schema = if container.serde_untagged {
            payload_expr.unwrap_or_else(|| {
                quote!(::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "null" }))
            })
        } else if let (Some(tag), Some(content)) = (&container.serde_tag, &container.serde_content)
        {
            if let Some(payload) = payload_expr {
                quote! {
                    {
                        let __payload = #payload;
                        ::laravel_rust_openapi_doc::__private::serde_json::json!({
                            "type": "object",
                            "properties": {
                                #tag: { "const": #wire_name },
                                #content: __payload
                            },
                            "required": [#tag, #content]
                        })
                    }
                }
            } else {
                quote! {
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "type": "object",
                        "properties": {
                            #tag: { "const": #wire_name }
                        },
                        "required": [#tag]
                    })
                }
            }
        } else if let Some(tag) = &container.serde_tag {
            if let Some(payload) = payload_expr {
                let record_mapping = is_newtype.then(|| {
                    quote! {
                        if let ::core::option::Option::Some(__ref_str) = __p
                            .get("$ref")
                            .and_then(::laravel_rust_openapi_doc::__private::serde_json::Value::as_str)
                        {
                            __discriminator_mapping.insert(
                                ::std::string::String::from(#wire_name),
                                ::laravel_rust_openapi_doc::__private::serde_json::Value::String(__ref_str.to_owned()),
                            );
                        }
                    }
                });
                quote! {
                    {
                        let mut __p = #payload;
                        #record_mapping
                        if __p.get("$ref").is_none()
                            && __p.get("properties").and_then(|v| v.as_object()).is_some()
                        {
                            if let ::core::option::Option::Some(__obj) = __p.as_object_mut() {
                                if let ::core::option::Option::Some(__props) = __obj.get_mut("properties").and_then(|v| v.as_object_mut()) {
                                    __props.insert(
                                        ::std::string::String::from(#tag),
                                        ::laravel_rust_openapi_doc::__private::serde_json::json!({ "const": #wire_name }),
                                    );
                                }
                                let __req = __obj
                                    .entry(::std::string::String::from("required"))
                                    .or_insert_with(|| ::laravel_rust_openapi_doc::__private::serde_json::json!([]));
                                if let ::core::option::Option::Some(__arr) = __req.as_array_mut() {
                                    let __tag_val = ::laravel_rust_openapi_doc::__private::serde_json::json!(#tag);
                                    if !__arr.contains(&__tag_val) {
                                        __arr.insert(0, __tag_val);
                                    }
                                }
                            }
                            __p
                        } else {
                            ::laravel_rust_openapi_doc::__private::serde_json::json!({
                                "allOf": [
                                    {
                                        "type": "object",
                                        "properties": { #tag: { "const": #wire_name } },
                                        "required": [#tag]
                                    },
                                    __p
                                ]
                            })
                        }
                    }
                }
            } else {
                quote! {
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "type": "object",
                        "properties": {
                            #tag: { "const": #wire_name }
                        },
                        "required": [#tag]
                    })
                }
            }
        } else if let Some(payload) = payload_expr {
            quote! {
                {
                    let __payload = #payload;
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "type": "object",
                        "properties": {
                            #wire_name: __payload
                        },
                        "required": [#wire_name]
                    })
                }
            }
        } else {
            quote! {
                ::laravel_rust_openapi_doc::__private::serde_json::json!({ "const": #wire_name })
            }
        };

        let variant_doc = va
            .openapi_description
            .clone()
            .or_else(|| extract_doc_comment(&variant.attrs));
        let variant_schema = if variant_doc.is_some() || va.openapi_deprecated {
            let insert_desc = variant_doc.map(|desc| {
                quote! {
                    __obj.insert(
                        ::std::string::String::from("description"),
                        ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from(#desc)),
                    );
                }
            });
            let insert_dep = va.openapi_deprecated.then(|| {
                quote! {
                    __obj.insert(
                        ::std::string::String::from("deprecated"),
                        ::laravel_rust_openapi_doc::__private::serde_json::Value::Bool(true),
                    );
                }
            });
            quote! {
                {
                    let mut __vschema = #variant_schema;
                    if let ::core::option::Option::Some(__obj) = __vschema.as_object_mut() {
                        #insert_desc
                        #insert_dep
                    }
                    __vschema
                }
            }
        } else {
            variant_schema
        };

        variant_schemas.push(variant_schema);
    }

    let mapping_init = tracks_discriminator_mapping.then(|| {
        quote! {
            let mut __discriminator_mapping = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
        }
    });

    // Emit an OpenAPI 3.1.0 `discriminator` object (`propertyName` + optional `mapping`) for
    // internally tagged (`#[serde(tag = "...")]`) and adjacently tagged
    // (`#[serde(tag = "...", content = "...")]`) enums. `mapping` is populated automatically for
    // internally tagged newtype variants whose payload resolves to a `$ref` component schema.
    let discriminator_stmt = if !container.serde_untagged
        && let Some(tag) = &container.serde_tag
    {
        if tracks_discriminator_mapping {
            Some(quote! {
                let mut __discriminator = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                __discriminator.insert(
                    ::std::string::String::from("propertyName"),
                    ::laravel_rust_openapi_doc::__private::serde_json::Value::String(::std::string::String::from(#tag)),
                );
                if !__discriminator_mapping.is_empty() {
                    __discriminator.insert(
                        ::std::string::String::from("mapping"),
                        ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__discriminator_mapping),
                    );
                }
                __root.insert(
                    ::std::string::String::from("discriminator"),
                    ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__discriminator),
                );
            })
        } else {
            Some(quote! {
                __root.insert(
                    ::std::string::String::from("discriminator"),
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({
                        "propertyName": #tag
                    }),
                );
            })
        }
    } else {
        None
    };

    Ok(quote! {
        impl #impl_generics ::laravel_rust_openapi_doc::OpenApiSchema for #ident #ty_generics #where_clause {
            #schema_name_fn

            fn schema(
                registry: &mut ::laravel_rust_openapi_doc::SchemaRegistry,
            ) -> ::laravel_rust_openapi_doc::__private::serde_json::Value {
                let _ = registry;
                let mut __root = ::laravel_rust_openapi_doc::__private::serde_json::Map::new();
                #mapping_init
                __root.insert(
                    ::std::string::String::from("oneOf"),
                    ::laravel_rust_openapi_doc::__private::serde_json::Value::Array(::std::vec![#(#variant_schemas),*]),
                );
                #discriminator_stmt
                let __schema = ::laravel_rust_openapi_doc::__private::serde_json::Value::Object(__root);
                let __container_constraints = #container_extra;
                __container_constraints.apply(__schema)
            }
        }
    })
}

fn build_field_required_expr(
    container: &ContainerAttrs,
    fa: &FieldAttrs,
    field_ty: &Type,
) -> TokenStream {
    let has_default = container.serde_default
        || fa.serde_default
        || fa.has_default_attr
        || fa.serde_skip_serializing_if;

    match fa.openapi_required {
        Some(true) => quote!(true),
        Some(false) => quote!(false),
        None => {
            if fa.validate_required {
                quote!(!<#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OMISSIBLE)
            } else if has_default {
                quote!(false)
            } else {
                quote!(!<#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OPTIONAL_FIELD)
            }
        }
    }
}

fn build_query_field_required_expr(
    container: &ContainerAttrs,
    fa: &FieldAttrs,
    field_ty: &Type,
) -> TokenStream {
    let has_default = container.serde_default
        || fa.serde_default
        || fa.has_default_attr
        || fa.serde_skip_serializing_if;

    match fa.openapi_required {
        Some(true) => quote!(true),
        Some(false) => quote!(false),
        None => {
            if fa.validate_required {
                quote!(!<#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OMISSIBLE)
            } else if has_default {
                quote!(false)
            } else {
                quote!(
                    !(<#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_OPTIONAL_FIELD
                        || <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_NULLABLE)
                )
            }
        }
    }
}

fn build_strip_null_stmt(
    fa: &FieldAttrs,
    field_ty: &Type,
    var_ident: &Ident,
) -> Option<TokenStream> {
    fa.is_skip_serializing_if_option_is_none().then(|| {
        quote! {
            let #var_ident = if <#field_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::IS_NULLABLE {
                ::laravel_rust_openapi_doc::schema::strip_nullable(#var_ident)
            } else {
                #var_ident
            };
        }
    })
}

fn build_field_encoding_stmt(wire_name: &str, fa: &FieldAttrs) -> Option<TokenStream> {
    let explicit = fa.openapi_encoding.as_ref();

    let content_type = explicit
        .and_then(|e| e.content_type.clone())
        .or_else(|| (!fa.validate_mimes.is_empty()).then(|| fa.validate_mimes.join(", ")))
        .or_else(|| fa.content_media_type.clone())
        .or_else(|| {
            fa.each.as_deref().and_then(|each| {
                (!each.validate_mimes.is_empty())
                    .then(|| each.validate_mimes.join(", "))
                    .or_else(|| each.content_media_type.clone())
            })
        });

    let style_variant = explicit.and_then(|e| e.style);
    let explode = explicit.and_then(|e| e.explode);
    let allow_reserved = explicit.and_then(|e| e.allow_reserved);
    let headers = explicit.map_or(&[][..], |e| e.headers.as_slice());

    if content_type.is_none()
        && style_variant.is_none()
        && explode.is_none()
        && allow_reserved.is_none()
        && headers.is_empty()
    {
        return None;
    }

    let set_content_type = content_type.map(|ct| quote!(.content_type(#ct)));
    let set_style = style_variant.map(|variant| {
        let ident = format_ident!("{variant}");
        quote!(.style(::laravel_rust_openapi_doc::spec::EncodingStyle::#ident))
    });
    let set_explode = explode.map(|b| quote!(.explode(#b)));
    let set_allow_reserved = allow_reserved.map(|b| quote!(.allow_reserved(#b)));
    let set_headers: Vec<TokenStream> = headers
        .iter()
        .map(|hdr| {
            let name = &hdr.name;
            let schema_expr = if let Some(ty) = &hdr.schema {
                quote!(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
            } else {
                quote!(
                    ::laravel_rust_openapi_doc::__private::serde_json::json!({ "type": "string" })
                )
            };
            let set_desc = hdr.description.as_ref().map(|d| quote!(.description(#d)));
            quote! {
                .header(
                    #name,
                    ::laravel_rust_openapi_doc::spec::HeaderSpec::new(#schema_expr) #set_desc,
                )
            }
        })
        .collect();

    Some(quote! {
        __encodings.insert(
            ::std::string::String::from(#wire_name),
            ::laravel_rust_openapi_doc::spec::EncodingSpec::new()
                #set_content_type
                #set_style
                #set_explode
                #set_allow_reserved
                #(#set_headers)*,
        );
    })
}

fn build_constraints_expr(fa: &FieldAttrs, description: Option<&str>) -> TokenStream {
    let mut setters = Vec::new();
    if let Some(title) = &fa.title {
        setters.push(
            quote!(__c.title = ::core::option::Option::Some(::std::string::String::from(#title));),
        );
    }
    if let Some(desc) = description {
        setters.push(quote!(__c.description = ::core::option::Option::Some(::std::string::String::from(#desc));));
    }
    if let Some(fmt) = &fa.format {
        setters.push(
            quote!(__c.format = ::core::option::Option::Some(::std::string::String::from(#fmt));),
        );
    }
    if let Some(enc) = &fa.content_encoding {
        setters.push(quote!(__c.content_encoding = ::core::option::Option::Some(::std::string::String::from(#enc));));
    }
    if let Some(mt) = &fa.content_media_type {
        setters.push(quote!(__c.content_media_type = ::core::option::Option::Some(::std::string::String::from(#mt));));
    }
    if let Some(cs_ty) = &fa.content_schema {
        setters.push(quote!(__c.content_schema = ::core::option::Option::Some(<#cs_ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry));));
    }
    if let Some(pat) = &fa.pattern {
        setters.push(
            quote!(__c.pattern = ::core::option::Option::Some(::std::string::String::from(#pat));),
        );
    }
    if let Some(np) = &fa.not_pattern {
        setters.push(quote!(__c.not_pattern = ::core::option::Option::Some(::std::string::String::from(#np));));
    }
    if let Some(v) = fa.min_length {
        setters.push(quote!(__c.min_length = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = fa.max_length {
        setters.push(quote!(__c.max_length = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = &fa.minimum {
        setters.push(quote!(__c.minimum = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = &fa.maximum {
        setters.push(quote!(__c.maximum = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = &fa.exclusive_minimum {
        setters.push(quote!(__c.exclusive_minimum = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = &fa.exclusive_maximum {
        setters.push(quote!(__c.exclusive_maximum = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = &fa.multiple_of {
        setters.push(quote!(__c.multiple_of = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = fa.min_items {
        setters.push(quote!(__c.min_items = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = fa.max_items {
        setters.push(quote!(__c.max_items = ::core::option::Option::Some(#v);));
    }
    if fa.unique_items {
        setters.push(quote!(__c.unique_items = ::core::option::Option::Some(true);));
    }
    if let Some(v) = fa.min_properties {
        setters.push(quote!(__c.min_properties = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = fa.max_properties {
        setters.push(quote!(__c.max_properties = ::core::option::Option::Some(#v);));
    }
    if let Some(ap) = &fa.additional_properties {
        let ap_expr = expand_additional_properties_expr(ap);
        setters.push(quote!(__c.additional_properties = ::core::option::Option::Some(#ap_expr);));
    }
    for pp in &fa.pattern_properties {
        let pat = &pp.pattern;
        let ty = &pp.schema;
        setters.push(quote! {
            __c.pattern_properties.insert(
                ::std::string::String::from(#pat),
                <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
            );
        });
    }
    for dr in &fa.dependent_required {
        let field = &dr.field;
        let reqs = &dr.requires;
        setters.push(quote! {
            __c.dependent_required.insert(
                ::std::string::String::from(#field),
                ::std::vec![#(::std::string::String::from(#reqs)),*],
            );
        });
    }
    for ds in &fa.dependent_schemas {
        let field = &ds.field;
        let ty = &ds.schema;
        setters.push(quote! {
            __c.dependent_schemas.insert(
                ::std::string::String::from(#field),
                <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
            );
        });
    }
    if let Some(v) = &fa.default_literal {
        setters.push(quote!(__c.default = ::core::option::Option::Some(#v);));
    } else if let Some(default_fn) = &fa.serde_default_fn {
        setters.push(quote! {
            __c.default = {
                #[allow(unused_imports)]
                use ::laravel_rust_openapi_doc::__private::{
                    DefaultProbe, FallbackDefault as _, SerializeDefault as _,
                };
                let __default_val = #default_fn();
                (&&DefaultProbe(&__default_val)).to_json_default()
            };
        });
    }
    if let Some(v) = &fa.openapi_example {
        setters.push(quote!(__c.example = ::core::option::Option::Some(#v);));
    }
    if !fa.openapi_examples.is_empty() {
        let vals = &fa.openapi_examples;
        setters.push(quote!(__c.examples = ::std::vec![#(#vals),*];));
    }
    if fa.openapi_deprecated {
        setters.push(quote!(__c.deprecated = true;));
    }
    if fa.openapi_read_only {
        setters.push(quote!(__c.read_only = true;));
    }
    if fa.openapi_write_only {
        setters.push(quote!(__c.write_only = true;));
    }
    if let Some(xml) = &fa.openapi_xml {
        let xml_expr = expand_xml_expr(xml);
        setters.push(quote!(__c.xml = ::core::option::Option::Some(#xml_expr);));
    }
    if let Some(docs) = &fa.openapi_external_docs {
        let docs_expr = expand_external_docs_expr(docs);
        setters.push(quote!(__c.external_docs = ::core::option::Option::Some(#docs_expr);));
    }
    if let Some(disc) = &fa.openapi_discriminator {
        let disc_expr = expand_discriminator_expr(disc);
        setters.push(quote!(__c.discriminator = ::core::option::Option::Some(#disc_expr);));
    }
    for (k, v) in &fa.openapi_extensions {
        setters.push(quote!(__c.extensions.insert(::std::string::String::from(#k), #v);));
    }
    if !fa.enum_values.is_empty() {
        let vals = &fa.enum_values;
        setters.push(quote!(__c.enum_values = ::std::vec![#(#vals),*];));
    }
    if !fa.not_enum_values.is_empty() {
        let vals = &fa.not_enum_values;
        setters.push(quote!(__c.not_enum_values = ::std::vec![#(#vals),*];));
    }
    if !fa.contains_values.is_empty() {
        let vals = &fa.contains_values;
        setters.push(quote!(__c.contains_values = ::std::vec![#(#vals),*];));
    }
    if !fa.not_contains_values.is_empty() {
        let vals = &fa.not_contains_values;
        setters.push(quote!(__c.not_contains_values = ::std::vec![#(#vals),*];));
    }
    if !fa.property_names.is_empty() {
        let names = &fa.property_names;
        setters.push(
            quote!(__c.property_names = ::std::vec![#(::std::string::String::from(#names)),*];),
        );
    }
    if !fa.required_keys.is_empty() {
        let keys = &fa.required_keys;
        setters.push(
            quote!(__c.required_keys = ::std::vec![#(::std::string::String::from(#keys)),*];),
        );
    }
    if let Some(each) = &fa.each {
        let inner_expr = build_constraints_expr(each, None);
        setters.push(
            quote!(__c.each = ::core::option::Option::Some(::std::boxed::Box::new(#inner_expr));),
        );
    }
    if !fa.rule_notes.is_empty() {
        let notes = &fa.rule_notes;
        setters
            .push(quote!(__c.rule_notes = ::std::vec![#(::std::string::String::from(#notes)),*];));
    }

    quote! {
        {
            let mut __c = ::laravel_rust_openapi_doc::schema::FieldConstraints::default();
            #(#setters)*
            __c
        }
    }
}

fn build_container_constraints_expr(
    container: &ContainerAttrs,
    description: Option<&str>,
    apply_deny_unknown_fields: bool,
) -> TokenStream {
    let mut setters = Vec::new();
    if let Some(desc) = description {
        setters.push(quote!(__c.description = ::core::option::Option::Some(::std::string::String::from(#desc));));
    }
    if container.openapi_deprecated {
        setters.push(quote!(__c.deprecated = true;));
    }
    if let Some(v) = &container.openapi_example {
        setters.push(quote!(__c.example = ::core::option::Option::Some(#v);));
    }
    if !container.openapi_examples.is_empty() {
        let vals = &container.openapi_examples;
        setters.push(quote!(__c.examples = ::std::vec![#(#vals),*];));
    }
    if let Some(v) = container.openapi_min_properties {
        setters.push(quote!(__c.min_properties = ::core::option::Option::Some(#v);));
    }
    if let Some(v) = container.openapi_max_properties {
        setters.push(quote!(__c.max_properties = ::core::option::Option::Some(#v);));
    }
    if let Some(ap) = &container.openapi_additional_properties {
        let ap_expr = expand_additional_properties_expr(ap);
        setters.push(quote!(__c.additional_properties = ::core::option::Option::Some(#ap_expr);));
    } else if apply_deny_unknown_fields && container.serde_deny_unknown_fields {
        setters.push(quote!(__c.additional_properties = ::core::option::Option::Some(::laravel_rust_openapi_doc::__private::serde_json::Value::Bool(false));));
    }
    for pp in &container.openapi_pattern_properties {
        let pat = &pp.pattern;
        let ty = &pp.schema;
        setters.push(quote! {
            __c.pattern_properties.insert(
                ::std::string::String::from(#pat),
                <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
            );
        });
    }
    for dr in &container.openapi_dependent_required {
        let field = &dr.field;
        let reqs = &dr.requires;
        setters.push(quote! {
            __c.dependent_required.insert(
                ::std::string::String::from(#field),
                ::std::vec![#(::std::string::String::from(#reqs)),*],
            );
        });
    }
    for ds in &container.openapi_dependent_schemas {
        let field = &ds.field;
        let ty = &ds.schema;
        setters.push(quote! {
            __c.dependent_schemas.insert(
                ::std::string::String::from(#field),
                <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry),
            );
        });
    }
    if let Some(xml) = &container.openapi_xml {
        let xml_expr = expand_xml_expr(xml);
        setters.push(quote!(__c.xml = ::core::option::Option::Some(#xml_expr);));
    }
    if let Some(docs) = &container.openapi_external_docs {
        let docs_expr = expand_external_docs_expr(docs);
        setters.push(quote!(__c.external_docs = ::core::option::Option::Some(#docs_expr);));
    }
    if let Some(disc) = &container.openapi_discriminator {
        let disc_expr = expand_discriminator_expr(disc);
        setters.push(quote!(__c.discriminator = ::core::option::Option::Some(#disc_expr);));
    }
    for (k, v) in &container.openapi_extensions {
        setters.push(quote!(__c.extensions.insert(::std::string::String::from(#k), #v);));
    }

    quote! {
        {
            let mut __c = ::laravel_rust_openapi_doc::schema::FieldConstraints::default();
            #(#setters)*
            __c
        }
    }
}

fn expand_additional_properties_expr(ap: &AdditionalPropertiesAttr) -> TokenStream {
    match ap {
        AdditionalPropertiesAttr::Bool(b) => {
            quote!(::laravel_rust_openapi_doc::__private::serde_json::Value::Bool(#b))
        }
        AdditionalPropertiesAttr::SchemaType(ty) => {
            quote!(<#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry))
        }
    }
}

fn expand_xml_expr(xml: &XmlAttr) -> TokenStream {
    let set_name = xml.name.as_ref().map(|v| quote!(.name(#v)));
    let set_ns = xml.namespace.as_ref().map(|v| quote!(.namespace(#v)));
    let set_prefix = xml.prefix.as_ref().map(|v| quote!(.prefix(#v)));
    let set_attr = xml.attribute.map(|v| quote!(.attribute(#v)));
    let set_wrapped = xml.wrapped.map(|v| quote!(.wrapped(#v)));
    let set_exts: Vec<TokenStream> = xml
        .extensions
        .iter()
        .map(|(k, v)| quote!(.extension(#k, #v)))
        .collect();
    quote! {
        ::laravel_rust_openapi_doc::spec::XmlSpec::new()
            #set_name
            #set_ns
            #set_prefix
            #set_attr
            #set_wrapped
            #(#set_exts)*
    }
}

pub(crate) fn expand_external_docs_expr(docs: &ExternalDocsAttr) -> TokenStream {
    let url = &docs.url;
    let set_desc = docs.description.as_ref().map(|v| quote!(.description(#v)));
    let set_exts: Vec<TokenStream> = docs
        .extensions
        .iter()
        .map(|(k, v)| quote!(.extension(#k, #v)))
        .collect();
    quote! {
        ::laravel_rust_openapi_doc::spec::ExternalDocumentation::new(#url)
            #set_desc
            #(#set_exts)*
    }
}

fn expand_discriminator_expr(disc: &DiscriminatorAttr) -> TokenStream {
    let prop = &disc.property_name;
    let map_stmts: Vec<TokenStream> = disc
        .mappings
        .iter()
        .map(|(k, target)| match target {
            DiscriminatorMappingTarget::RefString(s) => quote! {
                __disc = __disc.mapping(#k, #s);
            },
            DiscriminatorMappingTarget::SchemaType(ty) => quote! {
                {
                    let __ref_schema = <#ty as ::laravel_rust_openapi_doc::OpenApiSchema>::schema_ref(registry);
                    if let ::core::option::Option::Some(__ref_str) = __ref_schema
                        .get("$ref")
                        .and_then(::laravel_rust_openapi_doc::__private::serde_json::Value::as_str)
                    {
                        __disc = __disc.mapping(#k, __ref_str);
                    }
                }
            },
        })
        .collect();
    let set_exts: Vec<TokenStream> = disc
        .extensions
        .iter()
        .map(|(k, v)| quote!(__disc = __disc.extension(#k, #v);))
        .collect();
    quote! {
        {
            let mut __disc = ::laravel_rust_openapi_doc::spec::DiscriminatorSpec::new(#prop);
            #(#map_stmts)*
            #(#set_exts)*
            __disc
        }
    }
}

fn add_schema_bounds(generics: &Generics) -> Generics {
    let mut generics = generics.clone();
    for param in &mut generics.params {
        if let GenericParam::Type(tp) = param {
            tp.bounds
                .push(parse_quote!(::laravel_rust_openapi_doc::OpenApiSchema));
        }
    }
    generics
}

fn type_ends_with(ty: &Type, suffix: &str) -> bool {
    if let Type::Path(tp) = ty
        && let Some(seg) = tp.path.segments.last()
    {
        return seg.ident == format_ident!("{suffix}");
    }
    false
}

/// Detect structs expanded by `laravel::model::model` (`#[model]`), which injects
/// `#[serde(skip)] pub __connection: ::laravel::model::__Connection`.
fn is_laravel_model_struct(named: &syn::FieldsNamed) -> bool {
    named.named.iter().any(|field| {
        field
            .ident
            .as_ref()
            .is_some_and(|ident| ident == "__connection")
            && type_ends_with(&field.ty, "__Connection")
    })
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    use super::expand;

    #[test]
    fn internally_tagged_newtype_enum_emits_discriminator_and_mapping_tracking() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(tag = "kind", rename_all = "snake_case")]
            enum Pet {
                Cat(CatPayload),
                Dog(DogPayload),
            }
        };
        let tokens = expand(&input)
            .expect("expand internally tagged newtype enum")
            .to_string();
        assert!(tokens.contains("\"discriminator\""));
        assert!(tokens.contains("\"propertyName\""));
        assert!(tokens.contains("\"kind\""));
        assert!(tokens.contains("__discriminator_mapping"));
        assert!(tokens.contains("\"mapping\""));
    }

    #[test]
    fn internally_tagged_struct_and_unit_enum_emits_property_name_without_mapping_var() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(tag = "kind", rename_all = "snake_case")]
            enum Event {
                Ping,
                Created { id: u64 },
            }
        };
        let tokens = expand(&input)
            .expect("expand internally tagged enum")
            .to_string();
        assert!(tokens.contains("\"discriminator\""));
        assert!(tokens.contains("\"propertyName\""));
        assert!(tokens.contains("\"kind\""));
        assert!(!tokens.contains("__discriminator_mapping"));
    }

    #[test]
    fn adjacently_tagged_enum_emits_discriminator_property_name_only() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(tag = "type", content = "data", rename_all = "snake_case")]
            enum Message {
                Ping,
                Text(TextPayload),
            }
        };
        let tokens = expand(&input)
            .expect("expand adjacently tagged enum")
            .to_string();
        assert!(tokens.contains("\"discriminator\""));
        assert!(tokens.contains("\"propertyName\""));
        assert!(tokens.contains("\"type\""));
        assert!(!tokens.contains("__discriminator_mapping"));
    }

    #[test]
    fn untagged_externally_tagged_and_unit_enums_omit_discriminator() {
        let untagged: syn::DeriveInput = parse_quote! {
            #[serde(untagged)]
            enum Untagged {
                A(Foo),
                B(Bar),
            }
        };
        let external: syn::DeriveInput = parse_quote! {
            enum External {
                A(Foo),
                B { x: u32 },
            }
        };
        let unit: syn::DeriveInput = parse_quote! {
            #[serde(rename_all = "snake_case")]
            enum Status {
                Active,
                Inactive,
            }
        };

        for input in [untagged, external, unit] {
            let tokens = expand(&input).expect("expand enum").to_string();
            assert!(
                !tokens.contains("\"discriminator\""),
                "unexpected discriminator in: {tokens}"
            );
        }
    }

    #[test]
    fn expands_field_encoding_and_validate_mimes_into_property_encodings() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(rename_all = "camelCase")]
            struct UploadPayload {
                #[validate(file, mimes("image/png", "image/jpeg"))]
                profile_photo: UploadedFile,
                #[validate(each(image))]
                gallery_items: Vec<UploadedFile>,
                #[openapi(encoding(
                    content_type = "application/json",
                    style = "deepObject",
                    explode = true,
                    allow_reserved = false,
                    header(name = "X-Checksum", description = "SHA-256"),
                    header(name = "X-Part", schema = u32)
                ))]
                meta_payload: String,
                #[serde(flatten)]
                extra: ExtraFields,
            }
        };

        let tokens = expand(&input).expect("expand multipart struct").to_string();
        assert!(tokens.contains("fn property_encodings"));
        assert!(tokens.contains("\"profilePhoto\""));
        assert!(tokens.contains("\"image/png, image/jpeg\""));
        assert!(tokens.contains("\"galleryItems\""));
        assert!(tokens.contains("\"image/*\""));
        assert!(tokens.contains("\"metaPayload\""));
        assert!(tokens.contains("EncodingStyle :: DeepObject"));
        assert!(tokens.contains("explode (true)"));
        assert!(tokens.contains("allow_reserved (false)"));
        assert!(tokens.contains("\"X-Checksum\""));
        assert!(tokens.contains("\"X-Part\""));
        assert!(tokens.contains("ExtraFields"));
    }

    #[test]
    fn rejects_invalid_openapi_encoding_field_attributes() {
        let bad_style: syn::DeriveInput = parse_quote! {
            struct BadStyle {
                #[openapi(encoding(style = "matrix"))]
                field: String,
            }
        };
        assert!(
            expand(&bad_style)
                .unwrap_err()
                .to_string()
                .contains("unsupported `encoding(style = \"matrix\")`")
        );

        let missing_header_name: syn::DeriveInput = parse_quote! {
            struct MissingHeaderName {
                #[openapi(encoding(header(description = "Missing name")))]
                field: String,
            }
        };
        assert!(
            expand(&missing_header_name)
                .unwrap_err()
                .to_string()
                .contains("requires `name = \"...\"`")
        );

        let unknown_opt: syn::DeriveInput = parse_quote! {
            struct UnknownOpt {
                #[openapi(encoding(bogus = "x"))]
                field: String,
            }
        };
        assert!(
            expand(&unknown_opt)
                .unwrap_err()
                .to_string()
                .contains("unsupported `#[openapi(encoding(...))]` option")
        );
    }

    #[test]
    fn expands_deny_unknown_fields_and_json_schema_2020_12_and_openapi_schema_attrs() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(deny_unknown_fields)]
            #[openapi(
                xml(name = "Order", namespace = "https://example.com/ns", prefix = "ord"),
                external_docs(url = "https://docs.example.com/order", description = "Order docs"),
                min_properties = 1,
                max_properties = 12,
                pattern_property(pattern = "^meta_", schema = String),
                dependent_required(field = "card", requires = ["billing_zip"]),
                dependent_schema(field = "card", schema = BillingSchema),
                examples = [{ "id": 1 }],
                extension(key = "x-domain", value = "commerce"),
            )]
            struct StrictOrder {
                #[openapi(
                    exclusive_minimum = 0,
                    exclusive_maximum = 1000,
                    examples = [10, 20],
                    xml(attribute),
                    extension(key = "x-unit", value = "cents"),
                )]
                amount: u64,
                #[openapi(
                    content_encoding = "base64",
                    content_media_type = "application/json",
                    content_schema = DecodedPayload,
                )]
                encoded: String,
            }
        };

        let tokens = expand(&input).expect("expand strict order").to_string();
        assert!(tokens.contains("additional_properties"));
        assert!(tokens.contains("Value :: Bool (false)"));
        assert!(tokens.contains("XmlSpec :: new ()"));
        assert!(tokens.contains("ExternalDocumentation :: new"));
        assert!(tokens.contains("min_properties"));
        assert!(tokens.contains("max_properties"));
        assert!(tokens.contains("pattern_properties"));
        assert!(tokens.contains("dependent_required"));
        assert!(tokens.contains("dependent_schemas"));
        assert!(tokens.contains("exclusive_minimum"));
        assert!(tokens.contains("exclusive_maximum"));
        assert!(tokens.contains("content_encoding"));
        assert!(tokens.contains("content_schema"));
        assert!(tokens.contains("DecodedPayload"));
        assert!(tokens.contains("x-domain"));
        assert!(tokens.contains("x-unit"));
    }

    #[test]
    fn expands_deny_unknown_fields_on_enum_struct_variants() {
        let input: syn::DeriveInput = parse_quote! {
            #[serde(tag = "type", deny_unknown_fields)]
            enum StrictEvent {
                Created { id: u64 },
            }
        };
        let tokens = expand(&input).expect("expand enum").to_string();
        assert!(tokens.contains("\"additionalProperties\""));
        assert!(tokens.contains("Value :: Bool (false)"));
    }

    #[test]
    fn rejects_invalid_new_schema_attributes() {
        let missing_docs_url: syn::DeriveInput = parse_quote! {
            #[openapi(external_docs(description = "Missing url"))]
            struct BadDocs { a: u32 }
        };
        assert!(
            expand(&missing_docs_url)
                .unwrap_err()
                .to_string()
                .contains("requires `url = \"...\"`")
        );

        let missing_disc_prop: syn::DeriveInput = parse_quote! {
            #[openapi(discriminator(mapping("a" = Foo)))]
            struct BadDisc { a: u32 }
        };
        assert!(
            expand(&missing_disc_prop)
                .unwrap_err()
                .to_string()
                .contains("requires `property_name = \"...\"`")
        );

        let bad_ext: syn::DeriveInput = parse_quote! {
            #[openapi(extension(key = "x-only"))]
            struct BadExt { a: u32 }
        };
        assert!(
            expand(&bad_ext)
                .unwrap_err()
                .to_string()
                .contains("requires `value = ...`")
        );
    }

    #[test]
    fn emits_deprecated_on_unit_and_tagged_enums_and_base64_without_byte_format() {
        let unit_enum: syn::DeriveInput = parse_quote! {
            #[openapi(deprecated)]
            #[serde(rename_all = "snake_case")]
            enum LegacyState {
                Pending,
                Done,
            }
        };
        let unit_tokens = expand(&unit_enum)
            .expect("expand deprecated unit enum")
            .to_string();
        assert!(unit_tokens.contains("deprecated = true"));

        let tagged_enum: syn::DeriveInput = parse_quote! {
            #[openapi(deprecated)]
            #[serde(tag = "type", rename_all = "snake_case")]
            enum LegacyEvent {
                Ping,
                Payload(EventPayload),
            }
        };
        let tagged_tokens = expand(&tagged_enum)
            .expect("expand deprecated tagged enum")
            .to_string();
        assert!(tagged_tokens.contains("deprecated = true"));
        // `$ref` newtype variants are wrapped in `allOf` rather than mutating the `$ref` object
        assert!(tagged_tokens.contains("__p . get (\"$ref\") . is_none ()"));
        assert!(tagged_tokens.contains("\"allOf\""));

        let base64_struct: syn::DeriveInput = parse_quote! {
            struct EncodedInput {
                #[validate(base64)]
                data: String,
            }
        };
        let base64_tokens = expand(&base64_struct)
            .expect("expand base64 struct")
            .to_string();
        assert!(base64_tokens.contains("content_encoding"));
        assert!(base64_tokens.contains("\"base64\""));
        assert!(!base64_tokens.contains("\"byte\""));
    }

    #[test]
    fn expands_doc_comments_on_newtypes_enum_variants_and_variant_fields() {
        let newtype: syn::DeriveInput = parse_quote! {
            struct RunnerId(
                /// Unique runner identifier.
                String,
            );
        };
        let newtype_tokens = expand(&newtype).expect("expand newtype").to_string();
        assert!(newtype_tokens.contains("Unique runner identifier."));

        let unit_enum: syn::DeriveInput = parse_quote! {
            #[serde(rename_all = "snake_case")]
            enum RunnerState {
                /// Ready to accept jobs.
                Active,
                #[openapi(description = "Temporarily paused.", deprecated)]
                Paused,
                Offline,
            }
        };
        let unit_tokens = expand(&unit_enum)
            .expect("expand documented unit enum")
            .to_string();
        assert!(unit_tokens.contains("\"oneOf\""));
        assert!(unit_tokens.contains("Ready to accept jobs."));
        assert!(unit_tokens.contains("Temporarily paused."));
        assert!(unit_tokens.contains("\"deprecated\""));

        let tagged_enum: syn::DeriveInput = parse_quote! {
            #[serde(tag = "type", rename_all = "snake_case")]
            enum RunnerEvent {
                /// Fired when a runner registers.
                Registered {
                    /// Registered runner name.
                    #[openapi(example = "prod-macbook")]
                    name: String,
                },
            }
        };
        let tagged_tokens = expand(&tagged_enum)
            .expect("expand documented tagged enum")
            .to_string();
        assert!(tagged_tokens.contains("Fired when a runner registers."));
        assert!(tagged_tokens.contains("Registered runner name."));
        assert!(tagged_tokens.contains("prod-macbook"));
    }

    #[test]
    fn recognizes_option_is_none_skip_serializing_if_paths_and_expands_enum_parity() {
        use crate::attrs::is_option_is_none_path;

        assert!(is_option_is_none_path("Option::is_none"));
        assert!(is_option_is_none_path("std::option::Option::is_none"));
        assert!(is_option_is_none_path("::std::option::Option::is_none"));
        assert!(is_option_is_none_path("core::option::Option::is_none"));
        assert!(is_option_is_none_path("::core::option::Option::is_none"));
        assert!(is_option_is_none_path(" Option :: is_none "));
        assert!(!is_option_is_none_path("Vec::is_empty"));
        assert!(!is_option_is_none_path("custom::Option::is_none"));
        assert!(!is_option_is_none_path("is_none"));

        let dto: syn::DeriveInput = parse_quote! {
            struct Payload {
                #[serde(skip_serializing_if = "Option::is_none")]
                opt_short: Option<String>,
                #[serde(skip_serializing_if = "std::option::Option::is_none")]
                opt_std: Option<String>,
                #[serde(skip_serializing_if = "core::option::Option::is_none")]
                opt_core: Option<String>,
                #[serde(skip_serializing_if = "Vec::is_empty")]
                tags: Vec<String>,
            }
        };
        let dto_tokens = expand(&dto).expect("expand dto").to_string();
        assert_eq!(dto_tokens.matches("strip_nullable").count(), 3);
        assert!(dto_tokens.contains("fn as_parameters"));

        let enum_input: syn::DeriveInput = parse_quote! {
            #[serde(tag = "kind", default)]
            enum Event {
                Updated {
                    #[serde(skip_serializing_if = "Option::is_none")]
                    note: Option<String>,
                    #[validate(required)]
                    title: Sometimes<String>,
                    #[validate(required)]
                    id: String,
                    #[serde(skip_serializing_if = "Vec::is_empty")]
                    tags: Vec<String>,
                }
            }
        };
        let enum_tokens = expand(&enum_input).expect("expand enum").to_string();
        assert_eq!(enum_tokens.matches("strip_nullable").count(), 1);
        assert!(enum_tokens.contains("IS_OMISSIBLE"));
    }
}
