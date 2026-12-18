#![allow(dead_code)]

use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use pve_mock::{MockPve, PASSWORD};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use web::{AppState, Config, Timing};

pub const NAT: &str = "-A PREROUTING -p tcp -m tcp --dport 443 -j DNAT --to-destination 192.0.2.99:443";

pub struct Fixture {
    pub app: Router,
    pub state: AppState,
    pub mock: MockPve,
    pub dir: TempDir,
}

pub async fn start() -> Fixture {
    start_with(None).await
}

/// `legacy` cria o banco do WG Manager com o SQL informado.
pub async fn start_with(legacy: Option<&str>) -> Fixture {
    let mock = MockPve::start().await;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    write_certificate(&dir, &mock.leaf_der());
    std::fs::create_dir(root.join("work")).unwrap();
    if let Some(sql) = legacy {
        rusqlite::Connection::open(root.join("legacy.db")).unwrap().execute_batch(sql).unwrap();
    }
    let helper = helper::Config {
        socket: root.join("helper.sock"),
        allowed_uid: std::fs::metadata(&root).unwrap().uid(),
        pve_url: mock.url(),
        certificates: vec![root.join("pve.pem")],
        legacy_db: root.join("legacy.db"),
        nat_command: vec!["/bin/echo".into(), NAT.into()],
        work_dir: root.join("work"),
        state_dir: root.join("state"),
        run_dir: root.join("run"),
        pve_dir: root.join("pve"),
        ssh: "/usr/bin/false".into(),
    };
    let listener = helper::bind(&helper).unwrap();
    tokio::spawn(helper::serve(listener, helper));

    let config = Config {
        pve_url: mock.url(),
        helper_socket: root.join("helper.sock"),
        data_dir: root.join("data"),
        ..Config::default()
    };
    let timing = Timing {
        poll: Duration::from_millis(50),
        retry_max: Duration::from_millis(400),
        task_poll: Duration::from_millis(20),
    };
    let state = AppState::new(config, timing).unwrap();
    Fixture { app: web::router(state.clone()), state, mock, dir }
}

pub fn write_certificate(dir: &TempDir, der: &[u8]) {
    std::fs::write(dir.path().join("pve.pem"), pve_mock::pem(der)).unwrap();
}

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Reply {
    pub fn code(&self) -> &str {
        self.body["code"].as_str().unwrap_or_default()
    }
}

/// Um navegador: guarda o cookie e o token anti-CSRF.
#[derive(Clone)]
pub struct Browser {
    pub app: Router,
    pub ip: &'static str,
    pub cookie: Option<String>,
    pub csrf: Option<String>,
}

impl Fixture {
    pub fn browser(&self) -> Browser {
        Browser { app: self.app.clone(), ip: "192.0.2.100", cookie: None, csrf: None }
    }

    pub async fn login(&self, user: &str) -> Browser {
        let mut browser = self.browser();
        let reply = browser.login(user, PASSWORD).await;
        assert_eq!(reply.status, StatusCode::OK, "{reply:?}");
        let me = browser.get("/api/auth/me").await;
        browser.csrf = me.body["csrf"].as_str().map(Into::into);
        browser
    }
}

impl Browser {
    pub fn request(&self, method: Method, path: &str, body: Option<Value>) -> Request<Body> {
        let addr: SocketAddr = format!("{}:40000", self.ip).parse().unwrap();
        let mut request = Request::builder().method(method).uri(path).extension(ConnectInfo(addr));
        if let Some(cookie) = &self.cookie {
            request = request.header(header::COOKIE, format!("outro=1; __Host-proxhaven={cookie}"));
        }
        if let Some(csrf) = &self.csrf {
            request = request.header("x-csrf-token", csrf);
        }
        if body.is_some() {
            request = request.header(header::CONTENT_TYPE, "application/json");
        }
        request.body(body.map_or(Body::empty(), |b| Body::from(b.to_string()))).unwrap()
    }

    pub async fn send(&mut self, method: Method, path: &str, body: Option<Value>) -> Reply {
        let response = self.app.clone().oneshot(self.request(method, path, body)).await.unwrap();
        let (status, headers) = (response.status(), response.headers().clone());
        if let Some(cookie) = headers.get(header::SET_COOKIE) {
            let pair = cookie.to_str().unwrap().split(';').next().unwrap();
            self.cookie = pair.strip_prefix("__Host-proxhaven=").filter(|v| !v.is_empty()).map(Into::into);
        }
        let bytes = to_bytes(response.into_body(), 10 << 20).await.unwrap();
        Reply { status, headers, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null) }
    }

    pub async fn get(&mut self, path: &str) -> Reply {
        self.send(Method::GET, path, None).await
    }

    pub async fn post(&mut self, path: &str, body: Value) -> Reply {
        self.send(Method::POST, path, Some(body)).await
    }

    pub async fn login(&mut self, user: &str, password: &str) -> Reply {
        self.post("/api/auth/login", json!({ "username": user, "realm": "pve", "password": password })).await
    }
}
