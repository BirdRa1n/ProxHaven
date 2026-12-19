#![allow(dead_code)]

use std::net::SocketAddr;
use std::os::unix::fs::MetadataExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use protocol::tools::{DockerReply, ToolCode, ToolOp, ToolReply, ToolsRequest, Updates, Usage};
use protocol::{read_frame, write_frame};
use pve_mock::{MockPve, PASSWORD, TOTP};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tower::ServiceExt;
use web::{AppState, Config, Timing};

pub const NAT: &str = "-A PREROUTING -p tcp -m tcp --dport 443 -j DNAT --to-destination 192.0.2.99:443";

/// Pedidos que chegaram ao serviço de ferramentas simulado.
pub type ToolCalls = Arc<Mutex<Vec<ToolOp>>>;

pub struct Fixture {
    pub app: Router,
    pub state: AppState,
    pub mock: MockPve,
    pub tools: ToolCalls,
    pub dir: TempDir,
}

pub async fn start() -> Fixture {
    start_with(None).await
}

/// Faz as operações de arquivos de verdade e responde o resto com algo fixo. A conferência de quem
/// pede é testada no próprio serviço.
async fn fake_tools(listener: UnixListener, calls: ToolCalls) {
    while let Ok((mut stream, _)) = listener.accept().await {
        let calls = calls.clone();
        tokio::spawn(async move {
            let request: ToolsRequest = serde_json::from_slice(&read_frame(&mut stream, 1 << 20).await?)?;
            let mut body = Vec::new();
            stream.read_to_end(&mut body).await?;
            calls.lock().unwrap().push(request.op.clone());
            let mut content = Vec::new();
            let reply = match request.op {
                ToolOp::Files { op, .. } => match files::run(op, &files::Rules::default(), &mut body.as_slice()) {
                    Ok((reply, file)) => {
                        if let Some(mut file) = file {
                            std::io::Read::read_to_end(&mut file, &mut content)?;
                        }
                        ToolReply::Files(reply)
                    }
                    Err(e) => ToolReply::Refused { code: ToolCode::File(e.code), detail: e.detail },
                },
                ToolOp::Docker { .. } => ToolReply::Docker(DockerReply::Done),
                ToolOp::Usage { .. } => ToolReply::Usage(Usage { disks: Vec::new(), interfaces: Vec::new() }),
                ToolOp::Updates | ToolOp::Update { .. } => ToolReply::Updates(Updates {
                    current: "1.0.0".into(),
                    releases: Vec::new(),
                    installing: None,
                    failed: None,
                }),
                ToolOp::HostNet { .. } => {
                    ToolReply::Refused { code: ToolCode::NetInvalid, detail: Some("gateway".into()) }
                }
            };
            write_frame(&mut stream, &reply).await?;
            stream.write_all(&content).await
        });
    }
}

/// `legacy` cria o banco do WG Manager com o SQL informado.
pub async fn start_with(legacy: Option<&str>) -> Fixture {
    start_config(legacy, |_| {}).await
}

pub async fn start_config(legacy: Option<&str>, change: impl FnOnce(&mut Config)) -> Fixture {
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

    let tools = ToolCalls::default();
    let listener = UnixListener::bind(root.join("tools.sock")).unwrap();
    tokio::spawn(fake_tools(listener, tools.clone()));

    let mut config = Config {
        pve_url: mock.url(),
        helper_socket: root.join("helper.sock"),
        tools_socket: root.join("tools.sock"),
        data_dir: root.join("data"),
        ..Config::default()
    };
    change(&mut config);
    let timing = Timing {
        poll: Duration::from_millis(50),
        retry_max: Duration::from_millis(400),
        task_poll: Duration::from_millis(20),
    };
    let state = AppState::new(config, timing).unwrap();
    Fixture { app: web::router(state.clone()), state, mock, tools, dir }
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
    /// Endereço que um proxy diria ser o do visitante.
    pub told: Option<&'static str>,
    pub cookie: Option<String>,
    pub csrf: Option<String>,
}

impl Fixture {
    pub fn browser(&self) -> Browser {
        Browser { app: self.app.clone(), ip: "192.0.2.100", told: None, cookie: None, csrf: None }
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

impl Fixture {
    /// Entra com senha e código: já com as áreas sensíveis liberadas.
    pub async fn login_totp(&self, user: &str, realm: &str) -> Browser {
        let mut browser = self.browser();
        let form = json!({ "username": user, "realm": realm, "password": PASSWORD });
        assert_eq!(browser.post("/api/auth/login", form).await.body["totp"], true);
        assert_eq!(browser.post("/api/auth/totp", json!({ "code": TOTP })).await.status, StatusCode::OK);
        browser.csrf = browser.get("/api/auth/me").await.body["csrf"].as_str().map(Into::into);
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
        if let Some(told) = self.told {
            request = request.header("cf-connecting-ip", told);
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
