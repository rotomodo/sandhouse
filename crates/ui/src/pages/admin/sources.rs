//! Growth: which `?src=` links brought people, and how far each source's
//! sign-ups got (docs/guides/signup-sources.md has the same numbers as SQL).

use dioxus::prelude::*;

use super::{NOT_ADMIN, PageHead};
use crate::{Route, cache::loaded, error_text};
use models::admin::{Since, SourceFilter, SourceFunnel, SourceTeams};

/// What the page's `since` reads as: a window, or all time for "all".
/// Empty is the past 30 days.
fn window(since: &str) -> Option<Since> {
    match since {
        "" => Some(Since::Month),
        other => Since::from_slug(other),
    }
}

const WINDOWS: [(&str, &str); 5] =
    [("week", "7 days"), ("", "30 days"), ("quarter", "90 days"), ("year", "Year"), ("all", "All time")];

/// `/admin/sources`.
#[component]
pub fn AdminSources(since: String) -> Element {
    let picked = window(&since);
    let report = use_resource(use_reactive!(|picked| async move {
        api::admin::source_report(picked.map(|since| since.slug().to_owned()).unwrap_or_default())
            .await
            .map_err(|err| error_text(&err))
    }));

    let windows = rsx! {
        div { class: "segmented", role: "group", "aria-label": "Window",
            for (slug, label) in WINDOWS {
                Link {
                    key: "{label}",
                    class: if window(slug) == picked { "segmented-on" } else { "" },
                    to: Route::AdminSources { since: slug.to_owned() },
                    "{label}"
                }
            }
        }
    };
    let head = rsx! {
        PageHead { title: "Sign-up sources", trail: vec![(Route::AdminSources { since: String::new() }, "Sign-up sources")], {windows} }
        p { class: "form-hint", "From the "
            code { "?src=" }
            " tag on the link someone first arrived by. App sign-ups have no tag."
        }
    };

    let report = match loaded(report, "load sources") {
        Err(shown) => return rsx! { {head} {shown} },
        Ok(None) => return rsx! { p { class: "feed-note", "{NOT_ADMIN}" } },
        Ok(Some(report)) => report,
    };
    let total = report.funnel.iter().fold(SourceFunnel::default(), |sum, row| SourceFunnel {
        source: None,
        signups: sum.signups + row.signups,
        verified: sum.verified + row.verified,
        listed: sum.listed + row.listed,
        has_a_friend: sum.has_a_friend + row.has_a_friend,
        on_a_team: sum.on_a_team + row.on_a_team,
    });
    let most = report.funnel.iter().map(|row| row.signups).max().unwrap_or(1).max(1);

    rsx! {
        {head}
        if report.funnel.is_empty() {
            p { class: "form-hint", "No sign-ups." }
        } else {
            div { class: "admin-table-wrap",
                table { class: "admin-table admin-funnel",
                    thead {
                        tr {
                            th { scope: "col", "Source" }
                            th { scope: "col", class: "admin-num", "Sign-ups" }
                            th { scope: "col", class: "admin-num", "Verified" }
                            th { scope: "col", class: "admin-num", title: "Listed in Find people", "In Find people" }
                            th { scope: "col", class: "admin-num", title: "At least one accepted friend request", "Has a friend" }
                            th { scope: "col", class: "admin-num", title: "On a board with someone else", "On a team" }
                        }
                    }
                    tbody {
                        for row in report.funnel {
                            FunnelRow { key: "{row.source.as_deref().unwrap_or_default()}", row, most, joined: picked }
                        }
                    }
                    tfoot {
                        tr {
                            th { scope: "row", "Total" }
                            td { class: "admin-num", "{total.signups}" }
                            Share { n: total.verified, of: total.signups }
                            Share { n: total.listed, of: total.signups }
                            Share { n: total.has_a_friend, of: total.signups }
                            Share { n: total.on_a_team, of: total.signups }
                        }
                    }
                }
            }
        }
        section { class: "admin-fieldset",
            h2 { "Teams still going" }
            p { class: "form-hint",
                "All time, by the owner's source: boards four weeks old or more, with two members who opened it this week."
            }
            Teams { rows: report.teams }
        }
    }
}

#[component]
fn FunnelRow(row: SourceFunnel, most: i64, joined: Option<Since>) -> Element {
    rsx! {
        tr {
            th { scope: "row", SourceName { source: row.source.clone(), link: true, joined } }
            td { class: "admin-num",
                span { class: "admin-cell-bar",
                    span { class: "admin-bar-track",
                        span { class: "admin-bar-fill", style: "width: {row.signups * 100 / most}%" }
                    }
                    "{row.signups}"
                }
            }
            Share { n: row.verified, of: row.signups }
            Share { n: row.listed, of: row.signups }
            Share { n: row.has_a_friend, of: row.signups }
            Share { n: row.on_a_team, of: row.signups }
        }
    }
}

/// A count and what share of `of` it is.
#[component]
fn Share(n: i64, of: i64) -> Element {
    let percent = if of > 0 { n * 100 / of } else { 0 };
    rsx! {
        td { class: "admin-num",
            "{n} "
            span { class: "admin-share", "{percent}%" }
        }
    }
}

#[component]
fn Teams(rows: Vec<SourceTeams>) -> Element {
    if rows.is_empty() {
        return rsx! { p { class: "form-hint", "None yet." } };
    }
    rsx! {
        div { class: "admin-table-wrap admin-table-narrow",
            table { class: "admin-table",
                thead {
                    tr {
                        th { scope: "col", "Source" }
                        th { scope: "col", class: "admin-num", "Teams" }
                    }
                }
                tbody {
                    for row in rows {
                        tr { key: "{row.source.as_deref().unwrap_or_default()}",
                            th { scope: "row", SourceName { source: row.source.clone() } }
                            td { class: "admin-num", "{row.active_teams}" }
                        }
                    }
                }
            }
        }
    }
}

/// A source's tag, or "No tag"; with `link`, to the Users who signed up
/// with it (in the `joined` window, if any).
#[component]
pub(super) fn SourceName(
    source: Option<String>,
    #[props(default)] link: bool,
    #[props(default)] joined: Option<Since>,
) -> Element {
    let (slug, label, class) = match &source {
        Some(tag) => (tag.clone(), tag.clone(), "admin-tag"),
        None => (SourceFilter::UNTAGGED.to_owned(), "No tag".to_owned(), "admin-tag admin-tag-none"),
    };
    if !link {
        return rsx! { span { class, "{label}" } };
    }
    let to = Route::AdminUsers {
        q: String::new(),
        source: slug,
        sign_in: String::new(),
        status: String::new(),
        joined: joined.map(|since| since.slug().to_owned()).unwrap_or_default(),
    };
    rsx! { Link { class, to, "{label}" } }
}
