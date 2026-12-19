mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode, header};
use common::{start, start_config};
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

    fx.state.clock().advance(11 * MINUTE);
    assert_eq!(browser.login("admin", PASSWORD).await.status, StatusCode::OK);
}

#[tokio::test]
async fn one_house_counts_as_one_address_in_ipv6() {
    let fx = start().await;
    let mut browser = fx.browser();
    for ip in ["[2001:db8::1]", "[2001:db8::2:1]"].into_iter().cycle().take(8) {
        browser.ip = ip;
        assert_eq!(browser.login("admin", "errada").await.status.as_u16(), 401);
    }
    browser.ip = "[2001:db8::ffff]";
    assert_eq!(browser.login("admin", PASSWORD).await.status.as_u16(), 429);
    browser.ip = "[2001:db8:0:1::1]";
    assert_eq!(browser.login("admin", PASSWORD).await.status.as_u16(), 200);
}

#[tokio::test]
async fn a_stranger_cannot_lock_the_owner_out() {
    const IPS: [&str; 8] = [
        "198.51.100.1",
        "198.51.100.2",
        "198.51.100.3",
        "198.51.100.4",
        "198.51.100.5",
        "198.51.100.6",
        "198.51.100.7",
        "198.51.100.8",
    ];
    let fx = start().await;
    fx.login("viewer").await;
    let mut stranger = fx.browser();
    let mut refused = 0;
    for ip in IPS.into_iter().cycle().take(64) {
        stranger.ip = ip;
        // Variar maiúsculas não dá uma conta nova.
        let name = if refused % 2 == 0 { "viewer" } else { "Viewer" };
        refused += usize::from(stranger.login(name, "errada").await.status.as_u16() == 429);
    }
    assert_eq!(refused, 4, "a conta aceita 60 erros de endereços desconhecidos");
    stranger.ip = "203.0.113.9";
    assert_eq!(stranger.login("viewer", PASSWORD).await.status.as_u16(), 429);
    assert_eq!(fx.browser().login("viewer", PASSWORD).await.status.as_u16(), 200, "de casa, o dono entra");
}

#[tokio::test]
async fn the_visitor_address_comes_only_from_a_trusted_proxy() {
    let fx = start_config(None, |c| {
        c.trusted_proxies = vec!["192.0.2.100".parse().unwrap()];
        c.client_ip_header = Some("cf-connecting-ip".into());
    })
    .await;
    let login = |from: &'static str, told: &'static str| {
        let mut browser = fx.browser();
        browser.ip = from;
        browser.told = Some(told);
        async move {
            assert_eq!(browser.login("admin", PASSWORD).await.status, StatusCode::OK);
            browser.get("/api/auth/logins").await.body[0]["ip"].clone()
        }
    };
    assert_eq!(login("192.0.2.100", "203.0.113.7").await, "203.0.113.7");
    assert_eq!(login("192.0.2.100", "198.51.100.1, 203.0.113.8").await, "203.0.113.8", "o último é o do proxy");
    assert_eq!(login("192.0.2.100", "lixo").await, "192.0.2.100");
    assert_eq!(login("203.0.113.50", "203.0.113.7").await, "203.0.113.50", "não é o proxy");
}

#[tokio::test]
async fn unlocking_needs_password_and_code() {
    let fx = start().await;
    let mut browser = fx.login_totp("totp", "pve").await;
    let try_it = json!({ "op": "list", "path": "/" });
    assert_eq!(browser.post("/api/files/201", try_it.clone()).await.status, StatusCode::OK, "acabou de entrar");
    // Usar renova o prazo; o que a página faz sozinha, não.
    fx.state.clock().advance(10 * MINUTE);
    assert_eq!(browser.post("/api/files/201", try_it.clone()).await.status, StatusCode::OK);
    fx.state.clock().advance(16 * MINUTE);
    assert_eq!(browser.post("/api/files/201", try_it.clone()).await.code(), "auth.locked");

    let mut unlock = async |password: &str, code: &str| {
        browser.post("/api/auth/unlock", json!({ "password": password, "code": code })).await
    };
    assert_eq!(unlock("errada", TOTP).await.code(), "auth.invalid");
    assert_eq!(unlock(PASSWORD, "000000").await.code(), "auth.totp_invalid");
    assert_eq!(unlock(PASSWORD, TOTP).await.status, StatusCode::NO_CONTENT);
    assert_eq!(browser.post("/api/files/201", try_it).await.status, StatusCode::OK);
}

#[tokio::test]
async fn an_account_without_second_factor_cannot_unlock() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    assert_eq!(browser.post("/api/files/201", json!({ "op": "list", "path": "/" })).await.code(), "auth.locked");
    let reply = browser.post("/api/auth/unlock", json!({ "password": PASSWORD, "code": TOTP })).await;
    assert_eq!((reply.status, reply.code()), (StatusCode::FORBIDDEN, "auth.tfa_required"));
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
    assert_eq!((down.status, down.code()), (StatusCode::SERVICE_UNAVAILABLE, "pve.unreachable"));
    fx.mock.state().offline = false;
    assert_eq!(browser.get("/api/auth/me").await.status, StatusCode::OK);
}

#[tokio::test]
async fn new_proxmox_certificate_is_picked_up() {
    let fx = start().await;
    common::write_certificate(&fx.dir, pve_mock::self_signed().cert.der());
    let reply = fx.browser().login("admin", PASSWORD).await;
    assert_eq!((reply.status, reply.code()), (StatusCode::SERVICE_UNAVAILABLE, "pve.certificate"));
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
