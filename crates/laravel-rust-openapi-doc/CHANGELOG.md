# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.2](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.4.1...laravel-rust-openapi-doc-v0.4.2) - 2026-12-26

### Added

- add #[openapi(internal)] variant support to OpenApiErrors

## [0.4.1](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.4.0...laravel-rust-openapi-doc-v0.4.1) - 2026-12-25

### Added

- emit typed error_type enums in ProblemDetails error schemas

## [0.4.0](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.3.0...laravel-rust-openapi-doc-v0.4.0) - 2026-12-25

### Added

- [**breaking**] decouple Option<T> nullability from OpenAPI field omissibility
- add self-documenting middleware and request-guard system

### Other

- format code with rustfmt
- standardize GitHub templates and README header
- standardize workspace layout under crates/

## [0.3.0](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.2.0...laravel-rust-openapi-doc-v0.3.0) - 2026-12-23

### Added

- add laravel::lang localization support for specs, docs, errors, and CLI
- [**breaking**] target laravel-rust 0.5
- [**breaking**] remove inertia feature and Page support

### Other

- format code with rustfmt
- split README into index and concise docs guides
- document OpenApiErrors derive and ProblemJson defaults

## [0.2.0](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.1.2...laravel-rust-openapi-doc-v0.2.0) - 2026-12-22

### Added

- [**breaking**] add OpenApiErrors derive and enable ProblemJson on OpenAPI endpoints

## [0.1.2](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.1.1...laravel-rust-openapi-doc-v0.1.2) - 2026-12-22

### Added

- extract doc comments for enum variants, variant fields, and newtypes

## [0.1.1](https://github.com/nalejandroveron/laravel-rust-openapi-doc/compare/laravel-rust-openapi-doc-v0.1.0...laravel-rust-openapi-doc-v0.1.1) - 2026-12-21

### Fixed

- add docs.rs package metadata, CI, and release-plz workflows
