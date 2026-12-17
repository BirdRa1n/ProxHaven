mod common;

use std::time::Duration;

use axum::body::BodyDataStream;
use axum::http::{Method, StatusCode};
use common::{Browser, start};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};
use tower::ServiceExt;

const RESOURCES: &str = "GET /cluster/resources";

struct Events {
    body: BodyDataStream,
    buffer: String,
}

async fn listen(browser: &Browser) -> Events {
    let response = browser.app.clone().oneshot(browser.request(Method::GET, "/api/live", None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    Events { body: response.into_body().into_data_stream(), buffer: String::new() }
}

impl Events {
    /// Próximo evento, ou `None` se o canal foi encerrado.
    async fn next(&mut self) -> Option<(String, Value)> {
        loop {
            if let Some((event, rest)) = self.buffer.split_once("\n\n") {
                let field = |name: &str| event.lines().find_map(|l| l.strip_prefix(name)).map(str::trim);
                let parsed = field("event:")
                    .map(|e| (e.to_owned(), serde_json::from_str(field("data:").unwrap_or("null")).unwrap()));
                self.buffer = rest.to_owned();
                if parsed.is_some() {
                    return parsed;
                }
                continue;
            }
            let chunk = timeout(Duration::from_secs(3), self.body.next()).await.expect("evento em até 3 s")?;
            self.buffer.push_str(std::str::from_utf8(&chunk.unwrap()).unwrap());
        }
    }
}

#[tokio::test]
async fn polls_only_with_listeners() {
    let fx = start().await;
    let browser = fx.login("admin").await;
    fx.mock.clear_calls();
    sleep(Duration::from_millis(200)).await;
    assert_eq!(fx.mock.count(RESOURCES), 0);

    let mut events = listen(&browser).await;
    for _ in 0..3 {
        let (event, data) = events.next().await.unwrap();
        assert_eq!((event.as_str(), &data["guests"][0]["name"]), ("overview", &json!("web-demo")));
    }
    drop(events);
    sleep(Duration::from_millis(100)).await;
    let after = fx.mock.count(RESOURCES);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(fx.mock.count(RESOURCES), after, "ninguém mais está olhando");

    assert_eq!(listen(&browser).await.next().await.unwrap().0, "overview", "volta a consultar");
}

#[tokio::test]
async fn two_tabs_share_one_poll() {
    let fx = start().await;
    let browser = fx.login("admin").await;
    let (mut a, mut b) = (listen(&browser).await, listen(&browser).await);
    a.next().await;
    b.next().await;
    fx.mock.clear_calls();
    let mut cycles = 0;
    while cycles < 5 {
        assert!(a.next().await.is_some() && b.next().await.is_some());
        cycles += 1;
    }
    let calls = fx.mock.count(RESOURCES);
    assert!((4..=7).contains(&calls), "{calls} consultas em 5 ciclos");
}

#[tokio::test]
async fn users_never_share_data() {
    let fx = start().await;
    let (admin, viewer) = (fx.login("admin").await, fx.login("viewer").await);
    let (mut a, mut v) = (listen(&admin).await, listen(&viewer).await);
    for _ in 0..4 {
        assert_eq!(a.next().await.unwrap().1["guests"].as_array().unwrap().len(), 3);
        let seen = v.next().await.unwrap().1;
        let vmids: Vec<_> = seen["guests"].as_array().unwrap().iter().map(|g| g["vmid"].clone()).collect();
        assert_eq!(vmids, [json!(201)]);
    }
}

#[tokio::test]
async fn recovers_after_outage() {
    let fx = start().await;
    let browser = fx.login("admin").await;
    let mut events = listen(&browser).await;
    let last = events.next().await.unwrap().1["at"].as_u64().unwrap();
    fx.mock.state().offline = true;
    let since = loop {
        let (event, data) = events.next().await.unwrap();
        if event == "stale" {
            break data["since"].as_u64().unwrap();
        }
    };
    assert!(since >= last, "informa o horário dos últimos dados");
    sleep(Duration::from_millis(300)).await;
    fx.mock.state().offline = false;
    assert_eq!(events.next().await.unwrap().0, "overview", "um único aviso até voltar");
}

#[tokio::test]
async fn passing_refusal_does_not_end_live_data() {
    let fx = start().await;
    let browser = fx.login("admin").await;
    let mut events = listen(&browser).await;
    events.next().await;
    fx.mock.state().refuse_tickets = true;
    while events.next().await.unwrap().0 != "stale" {}
    fx.mock.state().refuse_tickets = false;
    assert_eq!(events.next().await.unwrap().0, "overview");
}

#[tokio::test]
async fn refused_ticket_ends_session_for_good() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let mut events = listen(&browser).await;
    fx.mock.state().refuse_tickets = true;
    while events.next().await.unwrap().0 != "expired" {}
    assert_eq!(browser.get("/api/auth/me").await.code(), "auth.expired", "o login é a única saída");
}

#[tokio::test]
async fn logout_closes_stream() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    let mut events = listen(&browser).await;
    events.next().await;
    browser.post("/api/auth/logout", json!({})).await;
    loop {
        match events.next().await {
            Some((event, _)) if event == "overview" => {}
            Some((event, _)) => {
                assert_eq!(event, "expired");
                break;
            }
            None => panic!("deveria avisar antes de fechar"),
        }
    }
    assert!(events.next().await.is_none());
}

#[tokio::test]
async fn watching_is_not_activity() {
    let fx = start().await;
    let mut browser = fx.login("admin").await;
    fx.state.clock().advance(Duration::from_secs(59 * 60));
    let mut events = listen(&browser).await;
    assert_eq!(events.next().await.unwrap().0, "overview");
    let background = browser.request(Method::GET, "/api/nodes/pve/history", None);
    let (mut parts, body) = background.into_parts();
    parts.headers.insert("x-proxhaven-background", "1".parse().unwrap());
    let reply = browser.app.clone().oneshot(axum::http::Request::from_parts(parts, body)).await.unwrap();
    assert_eq!(reply.status(), StatusCode::OK);
    fx.state.clock().advance(Duration::from_secs(2 * 60));
    while events.next().await.unwrap().0 != "expired" {}
    assert_eq!(browser.get("/api/auth/me").await.code(), "auth.expired");
}
