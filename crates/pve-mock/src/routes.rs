use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State as Extract};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use percent_encoding::percent_decode_str;
use serde_json::{Value, json};
use std::collections::HashMap;

use crate::data::{MockTask, history};
use crate::{PASSWORD, State, TOTP};

type Shared = Arc<Mutex<State>>;

#[derive(Clone)]
struct User(String);

pub fn router(state: Shared) -> Router {
    let private = Router::new()
        .route("/version", get(|| async { data(json!({ "version": "9.3.1", "release": "9.3" })) }))
        .route("/access/permissions", get(permissions))
        .route("/cluster/resources", get(resources))
        .route("/nodes/{node}/rrddata", get(node_history))
        .route("/nodes/{node}/tasks", get(tasks))
        .route("/nodes/{node}/tasks/{upid}/status", get(task_status))
        .route("/nodes/{node}/tasks/{upid}/log", get(task_log))
        .route("/nodes/{node}/{kind}/{vmid}/config", get(config))
        .route("/nodes/{node}/{kind}/{vmid}/rrddata", get(guest_history))
        .route("/nodes/{node}/lxc/{vmid}/interfaces", get(interfaces))
        .route("/nodes/{node}/qemu/{vmid}/agent/network-get-interfaces", get(agent))
        .route("/nodes/{node}/{kind}/{vmid}/status/{action}", post(power))
        .route("/nodes/{node}/lxc/{vmid}/termproxy", post(console))
        .route("/nodes/{node}/termproxy", post(node_console))
        .route("/nodes/{node}/vncwebsocket", get(node_websocket))
        .route("/nodes/{node}/qemu/{vmid}/vncproxy", post(console))
        .route("/nodes/{node}/{kind}/{vmid}/vncwebsocket", get(websocket))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));
    let public = Router::new().route("/access/ticket", post(ticket)).route("/access/domains", get(domains));
    Router::new()
        .nest("/api2/json", private.merge(public))
        .layer(middleware::from_fn_with_state(state.clone(), record))
        .with_state(state)
}

fn data(value: Value) -> Response {
    Json(json!({ "data": value })).into_response()
}

/// O Proxmox manda a mensagem de erro na linha de status, com corpo vazio em alguns casos.
fn fail(status: u16, message: &str) -> Response {
    let status = StatusCode::from_u16(status).expect("código HTTP");
    let mut response = status.into_response();
    let reason = hyper::ext::ReasonPhrase::try_from(message.as_bytes().to_vec());
    response.extensions_mut().insert(reason.expect("mensagem de uma linha"));
    response
}

fn missing(kind: &str, vmid: u32) -> Response {
    let dir = if kind == "lxc" { "lxc" } else { "qemu-server" };
    fail(500, &format!("Configuration file 'nodes/pve/{dir}/{vmid}.conf' does not exist"))
}

async fn record(Extract(state): Extract<Shared>, request: Request, next: Next) -> Response {
    let path = request.uri().path().trim_start_matches("/api2/json").to_owned();
    let offline = {
        let mut state = state.lock().unwrap();
        state.calls.push(format!("{} {path}", request.method()));
        state.offline
    };
    if offline {
        return fail(503, "Service Unavailable");
    }
    next.run(request).await
}

async fn authenticate(Extract(state): Extract<Shared>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let user = cookie(headers).and_then(|t| state.lock().unwrap().tickets.get(&t).cloned());
    let user = user.filter(|_| !state.lock().unwrap().refuse_tickets);
    let Some(user) = user else {
        return fail(401, "No ticket");
    };
    if request.method() != Method::GET {
        let csrf = headers.get("CSRFPreventionToken").and_then(|v| v.to_str().ok());
        if csrf != Some(&csrf_for(&user)) {
            return fail(401, "Permission denied - invalid csrf token");
        }
    }
    request.extensions_mut().insert(User(user));
    next.run(request).await
}

fn cookie(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get("cookie")?.to_str().ok()?;
    let value = raw.split("; ").find_map(|c| c.strip_prefix("PVEAuthCookie="))?;
    Some(percent_decode_str(value).decode_utf8().ok()?.into_owned())
}

fn csrf_for(user: &str) -> String {
    format!("CSRF:{user}")
}

fn allowed(user: &User, vmid: u32) -> bool {
    user.0 != "viewer@pve" || vmid == 201
}

fn form(body: &Bytes) -> HashMap<String, String> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

async fn ticket(Extract(state): Extract<Shared>, body: Bytes) -> Response {
    let form = form(&body);
    let field = |k: &str| form.get(k).cloned().unwrap_or_default();
    let mut user = field("username");
    if let Some(realm) = form.get("realm") {
        user = format!("{user}@{realm}");
    }
    let password = field("password");
    let mut state = state.lock().unwrap();
    let known = ["admin@pve", "viewer@pve", "totp@pve", "root@pam"].contains(&user.as_str());
    let renewing = state.tickets.get(&password) == Some(&user);

    let accepted = if let Some(challenge) = form.get("tfa-challenge") {
        known && challenge == &format!("PVE:!tfa!{user}") && password == format!("totp:{TOTP}")
    } else if renewing {
        !state.refuse_renewal
    } else {
        known && password == PASSWORD
    };
    if !accepted {
        return fail(401, "authentication failure");
    }
    if ["totp@pve", "root@pam"].contains(&user.as_str()) && !renewing && !form.contains_key("tfa-challenge") {
        return data(json!({
            "username": user, "ticket": format!("PVE:!tfa!{user}"), "NeedTFA": 1,
            "CSRFPreventionToken": csrf_for(&user),
        }));
    }
    let serial = state.next();
    let ticket = format!("PVE:{user}:{serial:08X}::segredo+/{serial}==");
    state.tickets.insert(ticket.clone(), user.clone());
    data(json!({ "username": user, "ticket": ticket, "CSRFPreventionToken": csrf_for(&user), "cap": {} }))
}

async fn domains() -> Response {
    data(json!([
        { "realm": "pve", "type": "pve", "comment": "Proxmox VE authentication server" },
        { "realm": "pam", "type": "pam", "comment": "Linux PAM standard authentication", "default": 1 },
    ]))
}

async fn permissions(Extension(user): Extension<User>, Query(query): Query<HashMap<String, String>>) -> Response {
    if let Some(path) = query.get("path") {
        let privileges = match (user.0.as_str(), path.as_str()) {
            ("viewer@pve", "/vms/201") => json!({ "VM.Audit": 1 }),
            ("viewer@pve", _) => json!({}),
            _ => json!({ "VM.Audit": 1, "VM.PowerMgmt": 1, "VM.Console": 1 }),
        };
        return data(json!({ path: privileges }));
    }
    data(if user.0 == "viewer@pve" {
        json!({ "/vms/201": { "VM.Audit": 1 } })
    } else {
        json!({
            "/": { "Sys.Modify": 1, "Sys.Audit": 1 },
            "/vms": { "VM.Audit": 1, "VM.PowerMgmt": 1, "VM.Console": 1 },
        })
    })
}

async fn resources(Extract(state): Extract<Shared>, Extension(user): Extension<User>) -> Response {
    data(state.lock().unwrap().resources(&user.0))
}

async fn config(
    Extract(state): Extract<Shared>,
    Extension(user): Extension<User>,
    Path((_, kind, vmid)): Path<(String, String, u32)>,
) -> Response {
    if !allowed(&user, vmid) {
        return fail(403, &format!("Permission check failed (/vms/{vmid}, VM.Audit)"));
    }
    let state = state.lock().unwrap();
    let Some(guest) = state.guests.get(&vmid).filter(|g| g.kind == kind) else {
        return missing(&kind, vmid);
    };
    let mut config = if kind == "lxc" {
        json!({ "ostype": "debian", "cores": guest.cores, "rootfs": format!("dados:vm-{vmid}-disk-0,size=20G") })
    } else {
        json!({ "ostype": "l26", "boot": "order=scsi0;net0", "scsi0": format!("local:vm-{vmid}-disk-0,size=20G") })
    };
    if let Some(ip) = guest.fixed_ip.as_ref().filter(|_| kind == "lxc") {
        config["net0"] = json!(format!("name=eth0,bridge=vmbr0,hwaddr=02:00:00:00:00:01,ip={ip},type=veth"));
    }
    if guest.onboot {
        config["onboot"] = json!(1);
    }
    data(config)
}

async fn node_history(Query(query): Query<HashMap<String, String>>) -> Response {
    data(history(true, true, query.get("timeframe").map(String::as_str)))
}

async fn guest_history(
    Extract(state): Extract<Shared>,
    Extension(user): Extension<User>,
    Path((_, kind, vmid)): Path<(String, String, u32)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    if !allowed(&user, vmid) {
        return fail(403, &format!("Permission check failed (/vms/{vmid}, VM.Audit)"));
    }
    match state.lock().unwrap().guests.get(&vmid) {
        Some(guest) => data(history(false, guest.running, query.get("timeframe").map(String::as_str))),
        None => missing(&kind, vmid),
    }
}

async fn interfaces(Extract(state): Extract<Shared>, Path((_, vmid)): Path<(String, u32)>) -> Response {
    let state = state.lock().unwrap();
    let Some(guest) = state.guests.get(&vmid) else {
        return missing("lxc", vmid);
    };
    if !guest.running {
        return data(Value::Null);
    }
    let ip = guest.ip.clone().map(|ip| format!("{ip}/24"));
    data(json!([
        { "name": "lo", "inet": "127.0.0.1/8", "inet6": "::1/128" },
        { "name": "docker0", "inet": "172.17.0.1/16" },
        { "name": "eth0", "inet": ip, "inet6": "fe80::1/64" },
    ]))
}

async fn agent(Extract(state): Extract<Shared>, Path((_, vmid)): Path<(String, u32)>) -> Response {
    let state = state.lock().unwrap();
    match state.guests.get(&vmid) {
        Some(guest) if guest.running && guest.agent => data(json!({ "result": [
            { "name": "lo", "ip-addresses": [{ "ip-address-type": "ipv4", "ip-address": "127.0.0.1", "prefix": 8 }] },
            { "name": "ens18", "ip-addresses": [
                { "ip-address-type": "ipv6", "ip-address": "fe80::2", "prefix": 64 },
                { "ip-address-type": "ipv4", "ip-address": guest.ip, "prefix": 24 },
            ] },
        ] })),
        Some(_) => fail(500, "QEMU guest agent is not running"),
        None => missing("qemu", vmid),
    }
}

async fn power(
    Extract(state): Extract<Shared>,
    Extension(user): Extension<User>,
    Path((_, kind, vmid, action)): Path<(String, String, u32, String)>,
) -> Response {
    if user.0 == "viewer@pve" {
        return fail(403, &format!("Permission check failed (/vms/{vmid}, VM.PowerMgmt)"));
    }
    let mut state = state.lock().unwrap();
    if !state.guests.contains_key(&vmid) {
        return missing(&kind, vmid);
    }
    let serial = state.next();
    let upid = format!("UPID:pve:{serial:08X}:0000AAAA:67000000:{kind}{action}:{vmid}:{}:", user.0);
    let task = MockTask { vmid, action, serial, polls_left: state.task_polls, error: state.task_error.clone() };
    state.tasks.insert(upid.clone(), task);
    data(json!(upid))
}

/// Cópia de segurança antiga, já concluída, para a lista não começar vazia.
pub const BACKUP_UPID: &str = "UPID:pve:00001A2B:0000BBBB:66FF0000:vzdump:201:admin@pve:";
const BACKUP_START: i64 = 1_765_000_000;
/// Horário das tarefas criadas no simulador: uma por segundo, depois da cópia de segurança.
const TASK_EPOCH: i64 = 1_766_000_000;

fn backup_log() -> Vec<String> {
    vec![
        "INFO: starting new backup job: vzdump 201 --storage dados --mode snapshot".into(),
        "INFO: Starting Backup of VM 201 (lxc)".into(),
        "INFO: CT Name: web-demo".into(),
        "INFO: creating vzdump archive 'vzdump-lxc-201.tar.zst'".into(),
        "INFO: Total bytes written: 1073741824 (1.0GiB, 210MiB/s)".into(),
        "INFO: Finished Backup of VM 201 (00:00:05)".into(),
        "TASK OK".into(),
    ]
}

async fn tasks(Extract(state): Extract<Shared>, Extension(user): Extension<User>) -> Response {
    let state = state.lock().unwrap();
    // Sem Sys.Audit, o Proxmox mostra só as tarefas da própria pessoa.
    let visible = |owner: &str| user.0 != "viewer@pve" || owner == user.0;
    let mut out = Vec::new();
    if visible("admin@pve") {
        out.push(json!({
            "upid": BACKUP_UPID, "node": "pve", "type": "vzdump", "id": "201", "user": "admin@pve",
            "starttime": BACKUP_START, "endtime": BACKUP_START + 5, "status": "OK",
        }));
    }
    for (upid, task) in &state.tasks {
        let owner = upid.split(':').nth(7).unwrap_or_default();
        if !visible(owner) {
            continue;
        }
        let kind = upid.split(':').nth(5).unwrap_or_default();
        let mut row = json!({
            "upid": upid, "node": "pve", "type": kind, "id": task.vmid.to_string(), "user": owner,
            "starttime": TASK_EPOCH + i64::from(task.serial),
        });
        if task.polls_left == 0 {
            row["endtime"] = json!(TASK_EPOCH + i64::from(task.serial) + 2);
            row["status"] = json!(task.error.clone().unwrap_or("OK".into()));
        }
        out.push(row);
    }
    data(json!(out))
}

#[derive(serde::Deserialize)]
struct LogQuery {
    #[serde(default)]
    start: usize,
    #[serde(default = "default_log_limit")]
    limit: usize,
}

fn default_log_limit() -> usize {
    50
}

async fn task_log(
    Extract(state): Extract<Shared>,
    Path((_, upid)): Path<(String, String)>,
    Query(query): Query<LogQuery>,
) -> Response {
    let state = state.lock().unwrap();
    let lines = if upid == BACKUP_UPID {
        backup_log()
    } else if let Some(task) = state.tasks.get(&upid) {
        let mut lines = vec![format!("{} {}: starting", task.action, task.vmid)];
        if task.polls_left == 0 {
            lines.push(match &task.error {
                Some(error) => format!("TASK ERROR: {error}"),
                None => "TASK OK".into(),
            });
        }
        lines
    } else {
        return fail(500, "no such task");
    };
    let out: Vec<Value> = lines
        .into_iter()
        .enumerate()
        .skip(query.start)
        .take(query.limit)
        .map(|(i, t)| json!({ "n": i + 1, "t": t }))
        .collect();
    data(json!(out))
}

async fn task_status(Extract(state): Extract<Shared>, Path((_, upid)): Path<(String, String)>) -> Response {
    let mut state = state.lock().unwrap();
    let Some(task) = state.tasks.get_mut(&upid) else {
        return fail(500, "no such task");
    };
    if task.polls_left > 0 {
        task.polls_left -= 1;
        return data(json!({ "upid": upid, "status": "running" }));
    }
    let (vmid, action, error) = (task.vmid, task.action.clone(), task.error.clone());
    if error.is_none()
        && let Some(guest) = state.guests.get_mut(&vmid)
    {
        guest.running = matches!(action.as_str(), "start" | "reboot");
    }
    data(json!({ "upid": upid, "status": "stopped", "exitstatus": error.unwrap_or("OK".into()) }))
}

async fn console(
    Extract(state): Extract<Shared>,
    Extension(user): Extension<User>,
    Path((_, vmid)): Path<(String, u32)>,
    body: Bytes,
) -> Response {
    if user.0 == "viewer@pve" {
        return fail(403, &format!("Permission check failed (/vms/{vmid}, VM.Console)"));
    }
    let mut state = state.lock().unwrap();
    let Some(kind) = state.guests.get(&vmid).map(|g| g.kind) else {
        return missing("lxc", vmid);
    };
    let serial = state.next();
    let ticket = format!("PVEVNC:{serial:08X}::console+/{serial}==");
    state.consoles.insert(ticket.clone(), vmid);
    let mut out = json!({ "port": 5900, "ticket": ticket, "user": user.0, "upid": "UPID:pve:console" });
    if kind == "qemu" {
        let form = form(&body);
        if form.get("websocket").map(String::as_str) != Some("1") {
            return fail(400, "Parameter verification failed.");
        }
        if form.get("generate-password").map(String::as_str) == Some("1") {
            out["password"] = json!("vnc-temp");
        }
    }
    data(out)
}

/// Terminal do servidor, guardado como a máquina 0.
async fn node_console(Extract(state): Extract<Shared>, Extension(user): Extension<User>) -> Response {
    if user.0 == "viewer@pve" {
        return fail(403, "Permission check failed (/nodes/pve, Sys.Console)");
    }
    let mut state = state.lock().unwrap();
    let serial = state.next();
    let ticket = format!("PVEVNC:{serial:08X}::node+/{serial}==");
    state.consoles.insert(ticket.clone(), 0);
    data(json!({ "port": 5901, "ticket": ticket, "user": user.0, "upid": "UPID:pve:console" }))
}

async fn node_websocket(
    state: Extract<Shared>,
    user: Extension<User>,
    Path(node): Path<String>,
    query: Query<HashMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    websocket(state, user, Path((node, "lxc".into(), 0)), query, upgrade).await
}

async fn websocket(
    Extract(state): Extract<Shared>,
    Extension(user): Extension<User>,
    Path((_, kind, vmid)): Path<(String, String, u32)>,
    Query(query): Query<HashMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let ticket = query.get("vncticket").cloned().unwrap_or_default();
    if state.lock().unwrap().consoles.get(&ticket) != Some(&vmid) {
        return fail(401, "invalid ticket");
    }
    let expected = (kind == "lxc").then(|| format!("{}:{ticket}\n", user.0));
    upgrade.protocols(["binary"]).on_upgrade(move |socket| echo(socket, expected))
}

/// Containers: espera a autenticação do termproxy, responde `OK` e ecoa. VMs: só ecoa.
async fn echo(mut socket: WebSocket, expected: Option<String>) {
    if let Some(expected) = expected {
        match socket.recv().await {
            Some(Ok(message)) if message.clone().into_data() == expected.as_bytes() => {}
            _ => return,
        }
        if socket.send(Message::Binary(Bytes::from_static(b"OK"))).await.is_err() {
            return;
        }
    }
    while let Some(Ok(message)) = socket.recv().await {
        let reply = match message {
            Message::Text(_) | Message::Binary(_) => Message::Binary(message.into_data()),
            Message::Close(_) => return,
            _ => continue,
        };
        if socket.send(reply).await.is_err() {
            return;
        }
    }
}
