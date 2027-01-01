use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Response, StatusCode, Uri};
use serde::Deserialize;

use crate::ConsoleState;
use crate::control::Availability;
use crate::html::Text;
use crate::inspection::{self, AddressBook, InspectionRows, TunnelName, TunnelRow};
use crate::routes::{render_page_start, respond, session_csrf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TunnelQuery {
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BookQuery {
    book: Option<String>,
}

fn invalid_selection() -> Response<Body> {
    respond(
        StatusCode::BAD_REQUEST,
        "text/plain; charset=utf-8",
        "invalid selection\n".to_owned(),
    )
}

pub(crate) async fn not_allowed() -> Response<Body> {
    respond(
        StatusCode::METHOD_NOT_ALLOWED,
        "text/plain; charset=utf-8",
        "method not allowed\n".to_owned(),
    )
}

fn query<T: serde::de::DeserializeOwned>(uri: &Uri) -> Option<T> {
    if uri.query().is_some_and(|raw| raw.len() > 512) {
        return None;
    }
    Query::<T>::try_from_uri(uri).ok().map(|query| query.0)
}

fn page(
    state: &Arc<ConsoleState>,
    headers: &HeaderMap,
    active: &str,
    availability: Availability,
) -> String {
    let csrf = session_csrf(state, headers);
    let mut html = render_page_start(
        state.config().theme(),
        state.config().title(),
        csrf.as_deref(),
        active,
        availability,
    );
    html.push_str("<main id=\"main\" class=\"inspection-layout\"><section class=\"panel\">");
    html
}

fn finish(mut html: String) -> Response<Body> {
    html.push_str("</section></main><footer>Read-only router console</footer></body></html>");
    respond(StatusCode::OK, "text/html; charset=utf-8", html)
}

fn availability<T>(html: &mut String, rows: &InspectionRows<T>) {
    html.push_str("<p data-availability=\"");
    html.push_str(rows.availability.as_str());
    html.push_str("\">");
    html.push_str(match rows.availability {
        Availability::Returned if rows.rows.is_empty() => "No entries were returned.",
        Availability::Returned => "Read-only snapshot.",
        Availability::Unsupported => "This control client does not support this view.",
        Availability::Unavailable => "The control source is currently unavailable.",
        Availability::Failed => "The control request failed or returned an unexpected shape.",
    });
    html.push_str("</p>");
    if rows.limited {
        html.push_str("<p class=\"notice\">Only the first 64 entries are shown.</p>");
    }
}

fn cell(html: &mut String, text: Option<&str>) {
    html.push_str("<td>");
    html.push_str(&Text::new(text.unwrap_or("\u{2014}")).to_string());
    html.push_str("</td>");
}

fn bool_value(value: Option<bool>) -> Option<&'static str> {
    match value {
        Some(true) => Some("Yes"),
        Some(false) => Some("No"),
        None => None,
    }
}

fn tunnel_table(html: &mut String, rows: &[TunnelRow], link: bool) {
    if rows.is_empty() {
        return;
    }
    html.push_str("<div class=\"inspection-table\"><table><thead><tr><th>Name</th><th>Type</th><th>Owner</th><th>Status</th><th>Enabled</th><th>Running</th><th>Connections</th></tr></thead><tbody>");
    for row in rows {
        html.push_str("<tr>");
        if link {
            html.push_str("<td><form action=\"/tunnels/detail\" method=\"get\"><button name=\"name\" value=\"");
            html.push_str(&Text::new(row.name.as_str()).to_string());
            html.push_str("\">");
            html.push_str(&Text::new(row.name.as_str()).to_string());
            html.push_str("</button></form></td>");
        } else {
            cell(html, Some(row.name.as_str()));
        }
        cell(html, row.kind.as_deref());
        cell(html, row.owner);
        cell(html, row.status.as_deref());
        cell(html, bool_value(row.enabled));
        cell(html, bool_value(row.running));
        let connections = row.active_connections.map(|value| value.to_string());
        cell(html, connections.as_deref());
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table></div><p class=\"empty\">A dash means the field was not provided. Network addresses, destinations and tunnel options are hidden.</p>");
}

pub(crate) async fn tunnels(
    State(state): State<Arc<ConsoleState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response<Body> {
    if uri.query().is_some_and(|raw| !raw.is_empty()) {
        return invalid_selection();
    }
    let rows = inspection::tunnel_inventory(&state.control().tunnel_inventory());
    let mut html = page(&state, &headers, "/tunnels", rows.availability);
    html.push_str("<h1>Tunnels</h1>");
    availability(&mut html, &rows);
    tunnel_table(&mut html, &rows.rows, true);
    finish(html)
}

pub(crate) async fn tunnel(
    State(state): State<Arc<ConsoleState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response<Body> {
    let Some(query) = query::<TunnelQuery>(&uri) else {
        return invalid_selection();
    };
    let Some(name) = TunnelName::parse(&query.name) else {
        return invalid_selection();
    };
    let rows = inspection::tunnel_detail(&name, &state.control().tunnel_detail(&name));
    let mut html = page(&state, &headers, "/tunnels", rows.availability);
    html.push_str("<h1>Tunnel details</h1><p><a href=\"/tunnels\">Back to tunnels</a></p>");
    availability(&mut html, &rows);
    tunnel_table(&mut html, &rows.rows, false);
    finish(html)
}

pub(crate) async fn book(
    State(state): State<Arc<ConsoleState>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response<Body> {
    let Some(query) = query::<BookQuery>(&uri) else {
        return invalid_selection();
    };
    let Some(book) = AddressBook::parse(query.book.as_deref().unwrap_or("local")) else {
        return invalid_selection();
    };
    let rows = inspection::address_book(book, &state.control().address_book(book));
    let mut html = page(&state, &headers, "/address-book", rows.availability);
    html.push_str("<h1>Address book</h1><nav class=\"book-tabs\" aria-label=\"Books\">");
    for option in AddressBook::ALL {
        html.push_str("<a href=\"/address-book?book=");
        html.push_str(option.name());
        html.push('"');
        if book == option {
            html.push_str(" aria-current=\"page\"");
        }
        html.push('>');
        html.push_str(option.name());
        html.push_str("</a>");
    }
    html.push_str("</nav>");
    availability(&mut html, &rows);
    if !rows.rows.is_empty() {
        html.push_str("<div class=\"inspection-table\"><table><thead><tr><th>Hostname</th><th>Destination</th></tr></thead><tbody>");
        for row in &rows.rows {
            html.push_str("<tr>");
            cell(&mut html, Some(&row.hostname));
            cell(
                &mut html,
                row.destination_present.then_some("Present (hidden)"),
            );
            html.push_str("</tr>");
        }
        html.push_str("</tbody></table></div>");
    }
    finish(html)
}
