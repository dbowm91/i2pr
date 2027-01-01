use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures_executor::block_on;
use i2pr_console::inspection::{AddressBook, TunnelName};
use i2pr_console::{
    ConsoleConfig, ConsoleSecret, ConsoleState, ControlClient, ControlReply, SecurityPolicy,
    SessionLimits, ThrottleLimits, router,
};
use serde_json::json;
use tower::util::ServiceExt;

const HOST: &str = "localhost:7070";

#[derive(Debug, Default)]
struct Fixture {
    calls: Mutex<Vec<String>>,
}

impl ControlClient for Fixture {
    fn router_info(&self) -> ControlReply {
        ControlReply::unsupported()
    }

    fn client_services(&self) -> ControlReply {
        ControlReply::unsupported()
    }

    fn tunnel_inventory(&self) -> ControlReply {
        self.calls
            .lock()
            .unwrap()
            .push("i2p.router.net.tunnels.i2ptunnel".to_owned());
        ControlReply::returned(json!({
            "i2p.router.net.tunnels.i2ptunnel": [
                {"name":"web","side":"client","kind":"http-client","enabled":false,"bind":"PRIVATE_BIND"},
                {"name":"x<svg>","side":"client","kind":"client","running":true,
                 "options":{"ProxyPassword":"SECRET_PASSWORD"},"destination":"SECRET_DESTINATION"}
            ]
        }))
    }

    fn tunnel_detail(&self, name: &TunnelName) -> ControlReply {
        self.calls
            .lock()
            .unwrap()
            .push(format!("get:{}", name.as_str()));
        match name.as_str() {
            "x<svg>" => ControlReply::returned(json!({
                "status":"success - options for x<svg>",
                "info":{"client":true,"status":"stopped","encryptedAddress":"SECRET_ADDRESS",
                    "rawConfig":{"name":"x<svg>","type":"client","startOnLoad":false,
                        "proxyPassword":"SECRET_PASSWORD"}}
            })),
            "error" => ControlReply::returned(json!({
                "status":"error - SECRET_ERROR", "info":{"rawConfig":{"name":"error"}}
            })),
            "wrong" => ControlReply::returned(json!({
                "status":"success", "info":{"rawConfig":{"name":"another"}}
            })),
            _ => ControlReply::failed("SECRET_ERROR"),
        }
    }

    fn address_book(&self, book: AddressBook) -> ControlReply {
        self.calls.lock().unwrap().push(book.selector().to_owned());
        match book {
            AddressBook::Local => ControlReply::returned(json!({
                (book.selector()): [{"hostname":"example.i2p","destination":"SECRET_DESTINATION"}]
            })),
            AddressBook::Private => ControlReply::unavailable("SECRET_ERROR"),
            AddressBook::Router => ControlReply::returned(json!({(book.selector()): []})),
            AddressBook::Published => ControlReply::unsupported(),
        }
    }
}

fn service(fixture: Arc<Fixture>, locked: bool) -> axum::Router {
    let address = "127.0.0.1:7070".parse().unwrap();
    let policy = if locked {
        SecurityPolicy::authenticated(
            address,
            ConsoleSecret::new("fixture-password"),
            SessionLimits::default(),
            ThrottleLimits::default(),
        )
        .unwrap()
    } else {
        SecurityPolicy::unauthenticated(
            address,
            SessionLimits::default(),
            ThrottleLimits::default(),
        )
        .unwrap()
    };
    router(Arc::new(ConsoleState::with_control(
        ConsoleConfig::new(i2pr_console::DEFAULT_THEME_NAME),
        policy,
        fixture,
    )))
}

async fn request(app: axum::Router, method: &str, path: &str, host: &str) -> (StatusCode, String) {
    let response = app
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header(header::HOST, host)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(
        response
            .headers()
            .contains_key(header::CONTENT_SECURITY_POLICY)
    );
    let bytes = axum::body::to_bytes(response.into_body(), 128 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text.contains("SECRET_"));
    assert!(!text.contains("PRIVATE_BIND"));
    (status, text)
}

#[test]
fn read_only_pages_render_data_and_issue_only_typed_requests() {
    block_on(async {
        let fixture = Arc::new(Fixture::default());
        let app = service(Arc::clone(&fixture), false);
        let (status, html) = request(app.clone(), "GET", "/tunnels", HOST).await;
        assert_eq!(status, StatusCode::OK);
        assert!(html.contains("web"));
        assert!(html.contains("x&lt;svg&gt;"));
        assert!(!html.contains("<svg>"));
        assert!(html.contains("<td>Yes</td>"));
        assert!(html.contains("<td>No</td>"));
        assert!(html.contains("action=\"/tunnels/detail\" method=\"get\""));

        let (_, detail) =
            request(app.clone(), "GET", "/tunnels/detail?name=x%3Csvg%3E", HOST).await;
        assert!(detail.contains("stopped"));
        assert!(detail.contains("x&lt;svg&gt;"));
        let (_, mismatch) = request(app.clone(), "GET", "/tunnels/detail?name=wrong", HOST).await;
        assert!(mismatch.contains("data-availability=\"failed\""));
        assert!(!mismatch.contains("another"));
        let (_, refused) = request(app.clone(), "GET", "/tunnels/detail?name=error", HOST).await;
        assert!(refused.contains("data-availability=\"failed\""));

        let (_, book) = request(app.clone(), "GET", "/address-book?book=local", HOST).await;
        assert!(book.contains("example.i2p"));
        assert!(book.contains("Present (hidden)"));
        let (_, private) = request(app.clone(), "GET", "/address-book?book=private", HOST).await;
        assert!(private.contains("data-availability=\"unavailable\""));
        let (_, router) = request(app.clone(), "GET", "/address-book?book=router", HOST).await;
        assert!(router.contains("No entries were returned."));
        let (_, published) = request(app, "GET", "/address-book?book=published", HOST).await;
        assert!(published.contains("data-availability=\"unsupported\""));
        assert_eq!(
            *fixture.calls.lock().unwrap(),
            [
                "i2p.router.net.tunnels.i2ptunnel",
                "get:x<svg>",
                "get:wrong",
                "get:error",
                "i2p.router.addressbook.local.list",
                "i2p.router.addressbook.private.list",
                "i2p.router.addressbook.router.list",
                "i2p.router.addressbook.published.list",
            ]
        );
    });
}

#[test]
fn invalid_selectors_and_browser_guards_never_call_control() {
    block_on(async {
        let fixture = Arc::new(Fixture::default());
        let app = service(Arc::clone(&fixture), false);
        for path in [
            "/tunnels?Action=delete",
            "/tunnels/detail",
            "/tunnels/detail?name=%2fprivate",
            "/tunnels/detail?name=a&name=b",
            "/tunnels/detail?name=a&Action=delete",
            "/address-book?book=unknown",
            "/address-book?book=local&SetConfig=1",
        ] {
            let (status, _) = request(app.clone(), "GET", path, HOST).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        }
        let (status, _) = request(app.clone(), "GET", "/tunnels", "evil.invalid").await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = request(app, "POST", "/tunnels", HOST).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let locked = service(Arc::clone(&fixture), true);
        for path in ["/tunnels", "/tunnels/detail?name=x", "/address-book"] {
            let (status, _) = request(locked.clone(), "GET", path, HOST).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
        }
        assert!(fixture.calls.lock().unwrap().is_empty());
    });
}

#[test]
fn bounded_rows_and_malformed_shapes_are_truthful() {
    use i2pr_console::Availability;
    use i2pr_console::inspection::{self, MAX_INSPECTION_ROWS};

    let book = AddressBook::Local;
    let entries: Vec<_> = (0..MAX_INSPECTION_ROWS + 1)
        .map(|index| json!({"hostname":format!("host-{index}.i2p"),"destination":"hidden"}))
        .collect();
    let rows = inspection::address_book(
        book,
        &ControlReply::returned(json!({(book.selector()): entries})),
    );
    assert_eq!(rows.availability, Availability::Returned);
    assert_eq!(rows.rows.len(), MAX_INSPECTION_ROWS);
    assert!(rows.limited);
    let invalid = inspection::address_book(
        book,
        &ControlReply::returned(json!({(book.selector()): [{"hostname":"<script>"}]})),
    );
    assert_eq!(invalid.availability, Availability::Failed);
    let missing = inspection::tunnel_inventory(&ControlReply::returned(json!({})));
    assert_eq!(missing.availability, Availability::Failed);
    let duplicate = inspection::tunnel_inventory(&ControlReply::returned(json!({
        "i2p.router.net.tunnels.i2ptunnel": [{"name":"same"},{"name":"same"}]
    })));
    assert_eq!(duplicate.availability, Availability::Failed);
}

#[test]
fn authenticated_read_requires_session_but_not_a_mutation_token() {
    block_on(async {
        let fixture = Arc::new(Fixture::default());
        let app = service(Arc::clone(&fixture), true);
        let login = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/login")
                    .header(header::HOST, HOST)
                    .header(header::ORIGIN, format!("http://{HOST}"))
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from("password=fixture-password"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(login.status(), StatusCode::SEE_OTHER);
        let session_prefix = format!("{}=", i2pr_console::security::headers::SESSION_COOKIE_NAME);
        let session = login
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| value.split(';').next())
            .find(|value| value.starts_with(&session_prefix))
            .unwrap()
            .to_owned();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/address-book?book=local")
                    .header(header::HOST, HOST)
                    .header(header::COOKIE, session)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        let bytes = axum::body::to_bytes(response.into_body(), 128 * 1024)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains("example.i2p"));
        assert!(!html.contains("SECRET_DESTINATION"));
        assert_eq!(
            fixture.calls.lock().unwrap().as_slice(),
            ["i2p.router.addressbook.local.list"]
        );
    });
}
