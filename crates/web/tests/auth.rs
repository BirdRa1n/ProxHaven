mod common;

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::{Method, StatusCode, header};
use common::start;
use pve_mock::{PASSWORD, TOTP};
use serde_json::json;

const MINUTE: Duration = Duration::from_secs(60);

#[tokio::test]
async fn cookie_flags() {
    let fx = start().await;
    let reply = fx.browser().login("admin", PASSWORD).await;
    let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("__Host-proxhaven="));
    for flag in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(cookie.split("; ").any(|f| f == flag), "{flag} ausente em {cookie}");
    }
    assert!(!reply.body.to_string().contains("PVE:") && !cookie.contains("PVE"));
}

#[tokio::test]
async fn me_describes_the_account() {
    let fx = start().await;
    let me = fx.login("admin").await.get("/api/auth/me").await.body;
    assert_eq!((&me["userid"], &me["capabilities"]["admin"]), (&json!("admin@pve"), &json!(true)));
    assert!(me["language"].is_null() && me["csrf"].as_str().unwrap().len() >= 32);
    let viewer = fx.login("viewer").await.get("/api/auth/me").await.body;
    assert_eq!(viewer["capabilities"]["admin"], json!(false));
}

#[tokio::test]
async fn realms_are_public() {
    let fx = start().await;
    let reply = fx.browser().get("/api/auth/realms").await;
    assert_eq!(reply.body[1], json!({ "id": "pam", "comment": "Linux PAM standard authentication", "default": true }));
}

#[tokio::test]
async fn session_id_changes_after_login() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let old = browser.clone();
    browser.login("admin", PASSWORD).await;
    assert_ne!(browser.cookie, old.cookie);
    assert_eq!({ old }.get("/api/auth/me").await.code(), "auth.expired", "a sessão anterior deixa de valer");
}

#[tokio::test]
async fn totp_login() {
    let fx = start().await;
    let mut browser = fx.browser();
    let first = browser.login("totp", PASSWORD).await;
    assert_eq!((first.status, &first.body["totp"]), (StatusCode::OK, &json!(true)));
    let pending = browser.cookie.clone();
    assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::UNAUTHORIZED, "ainda não entrou");
    let wrong = browser.post("/api/auth/totp", json!({ "code": "000000" })).await;
    assert_eq!((wrong.status, wrong.code()), (StatusCode::UNAUTHORIZED, "auth.totp_invalid"));
    let right = browser.post("/api/auth/totp", json!({ "code": TOTP })).await;
    assert_eq!(right.status, StatusCode::OK);
    assert_ne!(browser.cookie, pending);
    assert_eq!(browser.get("/api/auth/me").await.body["userid"], "totp@pve");
}

#[tokio::test]
async fn pending_totp_expires() {
    let fx = start().await;
    let mut browser = fx.browser();
    browser.login("totp", PASSWORD).await;
    fx.state.clock().advance(6 * MINUTE);
    assert_eq!(browser.post("/api/auth/totp", json!({ "code": TOTP })).await.code(), "auth.expired");
}

#[tokio::test]
async fn logout_invalidates_session() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let old = browser.clone();
    assert_eq!(browser.post("/api/auth/logout", json!({})).await.status, StatusCode::NO_CONTENT);
    assert_eq!(browser.cookie, None);
    assert_eq!({ old }.get("/api/auth/me").await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn ninth_failure_is_limited() {
    let fx = start().await;
    // Mesmo endereço, contas diferentes.
    let mut browser = fx.browser();
    for i in 0..8 {
        let reply = browser.login(&format!("conta{i}"), "errada").await;
        assert_eq!((reply.status, reply.code()), (StatusCode::UNAUTHORIZED, "auth.invalid"));
    }
    let limited = browser.login("admin", PASSWORD).await;
    assert_eq!((limited.status, limited.code()), (StatusCode::TOO_MANY_REQUESTS, "auth.rate_limited"));

    // Mesma conta, endereços diferentes, em IPv4 e variando maiúsculas.
    const IPS: [&str; 9] = [
        "198.51.100.1",
        "198.51.100.2",
        "198.51.100.3",
        "198.51.100.4",
        "198.51.100.5",
        "198.51.100.6",
        "198.51.100.7",
        "198.51.100.8",
        "198.51.100.9",
    ];
    for (i, ip) in IPS.into_iter().enumerate() {
        browser.ip = ip;
        let reply = browser.login("viewer", "errada").await;
        assert_eq!(reply.status.as_u16(), if i < 8 { 401 } else { 429 }, "tentativa {}", i + 1);
    }
    fx.state.clock().advance(11 * MINUTE);
    assert_eq!(browser.login("viewer", PASSWORD).await.status, StatusCode::OK);
}

#[tokio::test]
async fn parallel_guesses_do_not_bypass_the_limit() {
    let fx = start().await;
    let tries: Vec<_> = (0..20)
        .map(|_| {
            let mut browser = fx.browser();
            tokio::spawn(async move { browser.login("admin", "errada").await.status.as_u16() })
        })
        .collect();
    let mut refused = 0;
    for attempt in tries {
        refused += usize::from(attempt.await.unwrap() == 429);
    }
    assert_eq!(refused, 12);
    assert_eq!(fx.mock.count("POST /access/ticket"), 8);
}

#[tokio::test]
async fn successful_logins_are_not_limited() {
    let fx = start().await;
    for _ in 0..12 {
        fx.login("admin").await;
    }
}

#[tokio::test]
async fn post_without_csrf_is_403() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    for csrf in [None, Some("errado".to_owned())] {
        browser.csrf = csrf;
        let reply = browser.post("/api/auth/logout", json!({})).await;
        assert_eq!((reply.status, reply.code()), (StatusCode::FORBIDDEN, "csrf.invalid"));
    }
    assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::OK);
}

#[tokio::test]
async fn idle_session_expires() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.state.clock().advance(59 * MINUTE);
    assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::OK);
    fx.state.clock().advance(61 * MINUTE);
    let reply = browser.get("/api/auth/me").await;
    assert_eq!((reply.status, reply.code()), (StatusCode::UNAUTHORIZED, "auth.expired"));
}

#[tokio::test]
async fn absolute_limit() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    for _ in 0..15 {
        fx.state.clock().advance(30 * MINUTE);
        assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::OK);
    }
    fx.state.clock().advance(31 * MINUTE);
    assert_eq!(browser.get("/api/auth/me").await.code(), "auth.expired");
}

#[tokio::test]
async fn ticket_is_renewed() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.state.clock().advance(50 * MINUTE);
    browser.get("/api/auth/me").await;
    fx.mock.clear_calls();
    fx.state.clock().advance(20 * MINUTE);
    let requests: Vec<_> = (0..10)
        .map(|_| {
            let mut browser = browser.clone();
            tokio::spawn(async move { browser.get("/api/auth/me").await.status })
        })
        .collect();
    for request in requests {
        assert_eq!(request.await.unwrap(), StatusCode::OK);
    }
    assert_eq!(fx.mock.count("POST /access/ticket"), 1);
}

#[tokio::test]
async fn renew_failure_ends_session() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.state.clock().advance(50 * MINUTE);
    browser.get("/api/auth/me").await;
    fx.mock.state().refuse_renewal = true;
    fx.state.clock().advance(20 * MINUTE);
    assert_eq!(browser.get("/api/auth/me").await.code(), "auth.expired");
    fx.mock.state().refuse_renewal = false;
    assert_eq!(browser.get("/api/auth/me").await.code(), "auth.expired");
}

#[tokio::test]
async fn renewal_survives_a_proxmox_restart() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.state.clock().advance(50 * MINUTE);
    browser.get("/api/auth/me").await;
    fx.state.clock().advance(20 * MINUTE);
    fx.mock.state().offline = true;
    let down = browser.get("/api/auth/me").await;
    assert_eq!((down.status, down.code()), (StatusCode::BAD_GATEWAY, "pve.unreachable"));
    fx.mock.state().offline = false;
    assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::OK);
}

#[tokio::test]
async fn new_proxmox_certificate_is_picked_up() {
    let fx = start().await;
    common::write_certificate(&fx.dir, pve_mock::self_signed().cert.der());
    let reply = fx.browser().login("admin", PASSWORD).await;
    assert_eq!((reply.status, reply.code()), (StatusCode::BAD_GATEWAY, "pve.certificate"));
    common::write_certificate(&fx.dir, &fx.mock.leaf_der());
    assert_eq!(fx.browser().login("admin", PASSWORD).await.status, StatusCode::OK);
}

#[tokio::test]
async fn invalid_login_input_is_refused() {
    let fx = start().await;
    let long = "x".repeat(300);
    for (user, realm) in [("", "pve"), (long.as_str(), "pve"), ("a@pve", ""), ("a", "p/ve")] {
        let body = json!({ "username": user, "realm": realm, "password": "x" });
        let reply = fx.browser().send(Method::POST, "/api/auth/login", Some(body)).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{user} {realm}");
    }
    assert!(fx.mock.calls().is_empty());
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn logs_have_no_password() {
    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("web=trace,pve_client=trace,helper=trace,reqwest=trace")
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let fx = start().await;
    fx.browser().login("admin", "SENTINELA-SENHA").await;
    fx.login("admin").await.get("/api/auth/me").await;
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("admin@pve"), "a tentativa deve ser registrada: {text}");
    assert!(!text.contains("SENTINELA") && !text.contains(PASSWORD) && !text.contains("segredo"), "{text}");
}
