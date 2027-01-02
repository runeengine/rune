//! The pages people browse mods with, next to the sign-in and account pages of
//! [`registry_core::web`].
//!
//! | Route | |
//! |---|---|
//! | `GET /` | every mod, a page at a time |
//! | `GET /mods?q=&page=` | mods whose name contains the words |
//! | `GET /mods/@{scope}/{name}` | a mod at its newest version that is not yanked |
//! | `GET /mods/@{scope}/{name}/{version}` | a mod at a given version |

use crate::api::Registry;
use crate::store::{PackageStore, VersionRecord};
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use jiff::Timestamp;
use maud::{Html, display, html};
use registry_core::api::public_login;
use registry_core::web::{WebResult, page, signed_in_login};
use registry_core::{AccountDirectory, SiteStore, StoreError, if_available};
use rmod::{Inside, OutlineItem};
use rmod_api::paths;
use semver::Version;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// Page the header's search box sends its words to.
pub const SEARCH_PATH: &str = "/mods";

/// Mods listed on a page.
const PAGE_SIZE: u64 = 20;

type Shared<A, S, P, B> = State<Arc<Registry<A, S, P, B>>>;

/// The routes of the pages.
pub fn router<A, S, P, B>(registry: Arc<Registry<A, S, P, B>>) -> Router
where
    A: AccountDirectory + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: Send + Sync + 'static,
{
    Router::new()
        .route("/", get(search::<A, S, P, B>))
        .route(SEARCH_PATH, get(search::<A, S, P, B>))
        .route("/mods/{scope}/{name}", get(newest::<A, S, P, B>))
        .route("/mods/{scope}/{name}/{version}", get(version::<A, S, P, B>))
        .with_state(registry)
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(default)]
    q: String,
    page: Option<u64>,
}

/// A mod in a list: its newest version that is not yanked, or its newest if all are.
pub(crate) struct Listed {
    pub(crate) record: VersionRecord,
    /// Whether every version is yanked.
    yanked: bool,
}

/// One page of the mods whose name contains some words.
pub(crate) struct Found {
    pub(crate) mods: Vec<Listed>,
    /// Number of matching mods across all pages.
    pub(crate) total: u64,
}

/// The mods on `page`, from 1, of those whose name contains `query`, whatever its case.
pub(crate) async fn find(
    packages: &impl PackageStore,
    query: &str,
    page: u64,
) -> Result<Found, StoreError> {
    let offset = page.saturating_sub(1).saturating_mul(PAGE_SIZE);
    let found = packages
        .search(&query.trim().to_lowercase(), offset, PAGE_SIZE)
        .await?;
    let versions = packages.versions_of(&found.names).await?;
    Ok(Found {
        mods: versions.into_iter().filter_map(listed).collect(),
        total: found.total,
    })
}

fn listed(mut versions: Vec<VersionRecord>) -> Option<Listed> {
    let yanked = versions.iter().all(|v| v.yanked);
    let index = versions
        .iter()
        .rposition(|v| !v.yanked)
        .or(versions.len().checked_sub(1))?;
    Some(Listed {
        record: versions.swap_remove(index),
        yanked,
    })
}

async fn search<A, S, P, B>(
    State(registry): Shared<A, S, P, B>,
    Query(params): Query<SearchParams>,
    headers: HeaderMap,
) -> WebResult
where
    A: Send + Sync + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: Send + Sync + 'static,
{
    let login = signed_in_login(&registry.site, &headers).await?;
    let query = params.q.trim().to_lowercase();
    let page_number = params.page.unwrap_or(1).max(1);
    let found = find(&registry.packages, &query, page_number).await?;
    let pages = found.total.div_ceil(PAGE_SIZE).max(1);
    let page_link = |n: u64| {
        let mut url = form_query(SEARCH_PATH, &[("q", &query)]);
        if n > 1 {
            url.push(if query.is_empty() { '?' } else { '&' });
            url.push_str(&format!("page={n}"));
        }
        url
    };

    let content = html! {
        @if query.is_empty() {
            h1 { "Mods" }
            p.muted { "Mods published to the " (registry.web.site_name) "." }
        } @else {
            h1 { "Mods matching \u{201c}" (query) "\u{201d}" }
        }
        form method="get" action=(SEARCH_PATH) role="search" {
            p { input type="search" name="q" value=(query) placeholder="Search by name" aria-label="Search by name" autofocus[query.is_empty()]; }
        }
        @if found.mods.is_empty() {
            p.muted {
                @if query.is_empty() { "No mods are published yet." }
                @else { "No mod names contain \u{201c}" (query) "\u{201d}." }
            }
        } @else {
            p.muted {
                (found.total) @if found.total == 1 { " mod" } @else { " mods" }
            }
            table {
                @for m in &found.mods {
                    tr {
                        td {
                            a href=(mod_path(m.record.name())) { strong { (m.record.name()) } }
                            " " span.tag { (display(m.record.version())) }
                            @if m.yanked { " " span.tag { "yanked" } }
                        }
                        td.muted { (m.record.manifest.module.description.as_deref().unwrap_or("")) }
                    }
                }
            }
            @if pages > 1 {
                p {
                    @if page_number > 1 { a href=(page_link(page_number - 1)) { "\u{2190} Previous" } " " }
                    span.muted { "Page " (page_number) " of " (pages) }
                    @if page_number < pages { " " a href=(page_link(page_number + 1)) { "Next \u{2192}" } }
                }
            }
        }
    };
    let title = if query.is_empty() {
        String::new()
    } else {
        format!("\u{201c}{query}\u{201d}")
    };
    Ok(page(&registry.web, login.as_deref(), &title, content).into_response())
}

/// `path` with `params` as a query string, leaving out empty values.
fn form_query(path: &str, params: &[(&str, &str)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in params.iter().filter(|(_, v)| !v.is_empty()) {
        serializer.append_pair(key, value);
    }
    let query = serializer.finish();
    if query.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{query}")
    }
}

fn mod_path(name: &str) -> String {
    format!("/mods/{name}")
}

fn version_path(name: &str, version: &Version) -> String {
    format!("/mods/{name}/{version}")
}

async fn newest<A, S, P, B>(
    state: Shared<A, S, P, B>,
    Path((scope, name)): Path<(String, String)>,
    headers: HeaderMap,
) -> WebResult
where
    A: AccountDirectory + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: Send + Sync + 'static,
{
    mod_page(state, headers, format!("{scope}/{name}"), None).await
}

async fn version<A, S, P, B>(
    state: Shared<A, S, P, B>,
    Path((scope, name, version)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> WebResult
where
    A: AccountDirectory + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: Send + Sync + 'static,
{
    mod_page(state, headers, format!("{scope}/{name}"), Some(version)).await
}

/// A page answering that what was asked for does not exist, with the header.
fn not_found(
    registry_web: &registry_core::web::WebConfig,
    login: Option<&str>,
    message: Html,
) -> Response {
    let content = html! {
        h1 { "Not found" }
        p { (message) }
        p { a href="/" { "All mods" } }
    };
    (
        StatusCode::NOT_FOUND,
        page(registry_web, login, "Not found", content),
    )
        .into_response()
}

async fn mod_page<A, S, P, B>(
    State(registry): Shared<A, S, P, B>,
    headers: HeaderMap,
    name: String,
    version: Option<String>,
) -> WebResult
where
    A: AccountDirectory + 'static,
    S: SiteStore + 'static,
    P: PackageStore + 'static,
    B: Send + Sync + 'static,
{
    let login = signed_in_login(&registry.site, &headers).await?;
    let missing = |message: Html| Ok(not_found(&registry.web, login.as_deref(), message));
    // Names are checked before any lookup, like the API does.
    let mut versions = if rmod::is_valid_name(&name) {
        registry.packages.versions(&name).await?
    } else {
        Vec::new()
    };
    if versions.is_empty() {
        return missing(html! { "There is no mod named " code { (name) } "." });
    }
    versions.reverse(); // Newest first.

    let shown = match &version {
        None => versions.iter().find(|v| !v.yanked).unwrap_or(&versions[0]),
        Some(asked) => match asked
            .parse::<Version>()
            .ok()
            .and_then(|asked| versions.iter().find(|v| *v.version() == asked))
        {
            Some(record) => record,
            None => {
                return missing(html! {
                    a href=(mod_path(&name)) { (name) } " has no version " code { (asked) } "."
                });
            }
        },
    };

    // The name is valid, so it has both parts.
    let (scope_name, alias) = rmod::split_scope(&name);
    let scope_name = scope_name.unwrap_or_default();
    let publisher = &shown.published_by;
    let (scope, logins) = tokio::join!(
        registry.accounts.scope(scope_name),
        registry.accounts.logins(std::slice::from_ref(publisher)),
    );
    // The rest of the page needs no accounts.
    let (scope, logins) = (if_available(scope)?, if_available(logins)?);

    let module = &shown.manifest.module;
    let shown_version = shown.version();
    let schemas = registry.packages.schemas(&name, shown_version).await?;
    // They were checked when they were published.
    let read = |schema: &String| -> Result<Value, StoreError> {
        serde_json::from_str(schema).map_err(|e| StoreError::Backend(e.into()))
    };
    let config_schema = schemas.config.as_ref().map(read).transpose()?;
    let components = schemas.components.iter();
    let components = components
        .map(|(name, schema)| Ok((name, read(schema)?)))
        .collect::<Result<Vec<_>, StoreError>>()?;
    let date = |t: Timestamp| t.strftime("%Y-%m-%d").to_string();
    let content = html! {
        h1 { (name) " " span.tag { (display(shown_version)) } }
        @if shown.yanked {
            p.notice {
                "This version is yanked: projects already using it keep it, but no new project gets it."
            }
        }
        @if let Some(description) = &module.description {
            p { (description) }
        }

        h2 { "Use it" }
        p { "Add it to " code { "[mods]" } " in your project's manifest:" }
        pre { code { "[mods]\n" (alias) " = \"" (name) "@" (display(shown_version)) "\"" } }

        h2 { "About this version" }
        table {
            tr { th { "Published" } td {
                (date(shown.published_at))
                @if let Some(logins) = &logins { " by " (public_login(logins.get(publisher))) }
            } }
            tr {
                th { "Works with" }
                td {
                    @if shown.manifest.compat.is_empty() { span.muted { "any runtime" } }
                    @for (i, (runtime, versions)) in shown.manifest.compat.runtimes().enumerate() {
                        @if i > 0 { ", " }
                        code { (runtime) " " (display(versions)) }
                    }
                }
            }
            tr { th { "Size" } td { (size(shown.size)) } }
            tr { th { "Content hash" } td { code { (display(&shown.content_hash)) } } }
            tr { th { "Archive" } td { a href=(paths::download(&name, shown_version)) { "Download" } } }
        }

        @if let Some(schema) = &config_schema {
            h2 { "Config" }
            (config_section(alias, schema))
        }

        @if !components.is_empty() {
            h2 { "Components" }
            p { "Other mods can give these to entities, with values for each entity." }
            @for (name, schema) in &components {
                h3 { code { (name) } }
                (values_table(schema))
                @if let Some(component) = shown.manifest.components.get(*name) {
                    (signals_table("Signals", component.signals.iter().map(|(name, info)| (name, &info.description))))
                    (signals_table("Actions", component.actions.iter().map(|(name, info)| (name, &info.description))))
                }
            }
        }

        @if !shown.manifest.actions.is_empty() {
            h2 { "Actions" }
            p { "Projects can tell the mod to do these when something happens." }
            (signals_rows(shown.manifest.actions.iter().map(|(name, info)| (name, &info.description))))
        }

        h2 { "Dependencies" }
        @if shown.manifest.dependencies.is_empty() {
            p.muted { "None." }
        } @else {
            table {
                @for (name, dependency) in &shown.manifest.dependencies {
                    tr {
                        td { a href=(mod_path(name)) { (name) } }
                        td { code { (display(&dependency.version)) } }
                    }
                }
            }
        }

        h2 { "Versions" }
        table {
            @for record in &versions {
                tr {
                    td {
                        @if record.version() == shown_version {
                            strong { (display(record.version())) }
                        } @else {
                            a href=(version_path(&name, record.version())) { (display(record.version())) }
                        }
                        @if record.yanked { " " span.tag { "yanked" } }
                    }
                    td.muted { (date(record.published_at)) }
                }
            }
        }

        h2 { "Published by the members of " code { "@" (scope_name) } }
        @if let Some(scope) = &scope {
            p {
                @for (i, member) in scope.iter().flat_map(|scope| &scope.members).enumerate() {
                    @if i > 0 { ", " }
                    (public_login(member.login.as_ref()))
                }
            }
        } @else {
            p.muted { "Who they are cannot be shown right now." }
        }
        p { a href=(form_query(SEARCH_PATH, &[("q", &format!("@{scope_name}/"))])) { "Other mods in this scope" } }
    };
    let title = format!("{name} {shown_version}");
    Ok(page(&registry.web, login.as_deref(), &title, content).into_response())
}

/// What a project can write in the config of a mod, by its `schema`.
fn config_section(alias: &str, schema: &Value) -> Html {
    html! {
        p {
            "A project writes these in " code { "config/" (alias) ".toml" } ", which "
            code { "rune config new " (alias) } " makes. " code { (alias) } " is what it calls the mod."
        }
        (values_table(schema))
    }
}

/// The signals or actions of a component, by their names, with their descriptions. Nothing if there are none.
fn signals_table<'a>(
    title: &str,
    signals: impl ExactSizeIterator<Item = (&'a String, &'a Option<String>)>,
) -> Html {
    html! {
        @if signals.len() > 0 {
            h4 { (title) }
            (signals_rows(signals))
        }
    }
}

/// A table of signals or actions, by their names, with their descriptions.
fn signals_rows<'a>(signals: impl Iterator<Item = (&'a String, &'a Option<String>)>) -> Html {
    html! {
        table {
            @for (name, description) in signals {
                tr {
                    td { code { (name) } }
                    td { @if let Some(description) = description { (description) } }
                }
            }
        }
    }
}

/// The values that `schema` describes, and what is said of each.
fn values_table(schema: &Value) -> Html {
    let outline = rmod::outline(schema);
    let mut rows = Vec::new();
    config_rows(&mut rows, &outline.items, "");
    html! {
        @if rows.is_empty() {
            p.muted { "None." }
        } @else {
            table {
                @for (path, item) in &rows {
                    tr {
                        td { code { (path) } }
                        td {
                            @for text in [item.title, item.description].into_iter().flatten() {
                                div { (cut(text)) }
                            }
                            div.muted {
                                (cut(&item.kind))
                                @if item.required { "; required" }
                                @if item.project_only { "; only the project decides it, not a mod" }
                                @if let Some(default) = item.default {
                                    "; " code { (cut(&default.to_string())) } " by default"
                                }
                            }
                        }
                    }
                }
            }
        }
        @if outline.is_cut {
            p.muted { "There is more, which the schema in the archive describes." }
        }
    }
}

/// Adds `items`, which are in what `path` leads to, and those in them to `rows`, by their paths.
fn config_rows<'a>(
    rows: &mut Vec<(String, &'a OutlineItem<'a>)>,
    items: &'a [OutlineItem<'a>],
    path: &str,
) {
    for item in items {
        let path = format!("{path}{}", cut(item.name));
        rows.push((path.clone(), item));
        match &item.inside {
            Some(Inside::Table(items)) => config_rows(rows, items, &format!("{path}.")),
            Some(Inside::Named(items)) => config_rows(rows, items, &format!("{path}.<name>.")),
            Some(Inside::List(items)) => config_rows(rows, items, &format!("{path}[].")),
            None => {}
        }
    }
}

/// The start of `text`, if it is long: with `$ref`s, a schema can have the same text many times.
fn cut(text: &str) -> String {
    const MAX: usize = 500;
    let mut chars = text.chars();
    let mut start: String = chars.by_ref().take(MAX).collect();
    if chars.next().is_some() {
        start += "...";
    }
    start
}

/// `bytes` for people, such as `12.3 KiB`.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["bytes", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(size(42), "42 bytes");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(5 * 1024 * 1024), "5.0 MiB");
    }

    #[test]
    fn query_strings() {
        assert_eq!(form_query("/mods", &[("q", "")]), "/mods");
        assert_eq!(form_query("/mods", &[("q", "a b&c")]), "/mods?q=a+b%26c");
    }
}
