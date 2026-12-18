use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, Request, State as Extract};
use axum::http::{Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::{ACCOUNT, Access, MockTunnel, State, TOKEN};

type Shared = Arc<Mutex<State>>;
type Params = Query<HashMap<String, String>>;

pub fn router(state: Shared) -> Router {
    let tunnels = Router::new()
        .route("/", get(list_tunnels).post(create_tunnel))
        .route("/{id}", get(show_tunnel).delete(delete_tunnel))
        .route("/{id}/token", get(tunnel_token))
        .route("/{id}/configurations", get(show_config).put(save_config));
    let records = Router::new()
        .route("/", get(list_records).post(create_record))
        .route("/batch", post(batch))
        .route("/{id}", delete(delete_record).patch(edit_record));
    Router::new()
        .nest("/client/v4/accounts/{account}/cfd_tunnel", tunnels)
        .route("/client/v4/zones", get(list_zones))
        .nest("/client/v4/zones/{zone}/dns_records", records)
        .fallback(|| async { fail(404, 7003, "Could not route to the requested path") })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

fn ok(result: impl Into<Value>) -> Response {
    Json(json!({ "success": true, "errors": [], "messages": [], "result": result.into() })).into_response()
}

fn fail(status: u16, code: u32, message: &str) -> Response {
    let body = json!({
        "success": false, "errors": [{ "code": code, "message": message }], "messages": [], "result": null,
    });
    (StatusCode::from_u16(status).expect("código HTTP"), Json(body)).into_response()
}

fn page(items: Vec<Value>, query: &HashMap<String, String>, cap: usize) -> Response {
    let number = |key: &str, default| query.get(key).and_then(|v| v.parse().ok()).unwrap_or(default);
    let (page, per_page) = (number("page", 1), number("per_page", 20).min(cap));
    let total = items.len();
    let items: Vec<_> = items.into_iter().skip((page - 1) * per_page).take(per_page).collect();
    let info = json!({ "page": page, "per_page": per_page, "count": items.len(), "total_count": total });
    Json(json!({ "success": true, "errors": [], "messages": [], "result": items, "result_info": info })).into_response()
}

/// Registra a chamada, aplica as respostas fixas e confere o token e as permissões.
async fn guard(Extract(state): Extract<Shared>, request: Request, next: Next) -> Response {
    let uri = request.uri();
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    let path = uri.path().trim_start_matches("/client/v4").to_owned();
    let call = format!("{} {path}{query}", request.method());
    let (canned, access) = {
        let mut state = state.lock().unwrap();
        state.calls.push(call.clone());
        let canned = state.canned.iter().find(|c| call.contains(&c.call)).cloned();
        (canned, if path.starts_with("/zones") { state.dns_access } else { state.tunnel_access })
    };
    if let Some(canned) = canned {
        let status = StatusCode::from_u16(canned.status).expect("código HTTP");
        return (status, [("location", "/client/v4/desvio")], canned.body).into_response();
    }
    let token = request.headers().get("authorization").and_then(|v| v.to_str().ok());
    if token != Some(&format!("Bearer {TOKEN}")) {
        return fail(403, 9109, "Invalid access token");
    }
    // O token de um túnel só é entregue a quem pode alterá-lo.
    let reading = request.method() == Method::GET && !path.ends_with("/token");
    if access < if reading { Access::Read } else { Access::Write } {
        return fail(403, 10000, "Authentication error");
    }
    next.run(request).await
}

fn tunnel_json(t: &MockTunnel) -> Value {
    json!({
        "id": t.id, "name": t.name, "status": t.status, "config_src": t.config_src,
        "account_tag": ACCOUNT, "created_at": "2026-01-01T00:00:00Z", "deleted_at": null, "tun_type": "cfd_tunnel",
    })
}

async fn list_tunnels(Extract(state): Extract<Shared>, Query(query): Params) -> Response {
    let state = state.lock().unwrap();
    page(state.tunnels.iter().map(tunnel_json).collect(), &query, state.page_cap)
}

async fn create_tunnel(Extract(state): Extract<Shared>, Json(body): Json<Value>) -> Response {
    let mut state = state.lock().unwrap();
    let text = |key: &str, default: &str| body[key].as_str().unwrap_or(default).to_owned();
    let name = text("name", "");
    if state.tunnels.iter().any(|t| t.name == name) {
        return fail(409, 1013, "You already have a tunnel with this name");
    }
    state.serial += 1;
    let tunnel = MockTunnel {
        id: format!("33333333-3333-4333-8333-{:012}", state.serial),
        name,
        status: "inactive".into(),
        config_src: text("config_src", "local"),
        config: Value::Null,
    };
    let reply = tunnel_json(&tunnel);
    state.tunnels.push(tunnel);
    ok(reply)
}

fn no_tunnel() -> Response {
    fail(404, 1003, "Tunnel not found")
}

async fn show_tunnel(Extract(state): Extract<Shared>, Path((_, id)): Path<(String, String)>) -> Response {
    let state = state.lock().unwrap();
    state.tunnels.iter().find(|t| t.id == id).map_or_else(no_tunnel, |t| ok(tunnel_json(t)))
}

async fn delete_tunnel(Extract(state): Extract<Shared>, Path((_, id)): Path<(String, String)>) -> Response {
    let mut state = state.lock().unwrap();
    let Some(at) = state.tunnels.iter().position(|t| t.id == id) else {
        return no_tunnel();
    };
    if state.tunnels[at].status == "healthy" {
        return fail(400, 1022, "Cannot delete tunnel because it has active connections");
    }
    ok(tunnel_json(&state.tunnels.remove(at)))
}

async fn tunnel_token(Extract(state): Extract<Shared>, Path((_, id)): Path<(String, String)>) -> Response {
    let state = state.lock().unwrap();
    state.tunnels.iter().find(|t| t.id == id).map_or_else(no_tunnel, |t| ok(format!("segredo-de-{}", t.name)))
}

fn config_json(t: &MockTunnel) -> Value {
    json!({ "tunnel_id": t.id, "account_id": ACCOUNT, "version": 1, "source": t.config_src, "config": t.config })
}

async fn show_config(Extract(state): Extract<Shared>, Path((_, id)): Path<(String, String)>) -> Response {
    let state = state.lock().unwrap();
    state.tunnels.iter().find(|t| t.id == id).map_or_else(no_tunnel, |t| ok(config_json(t)))
}

/// Substitui a configuração inteira. A última regra precisa valer para qualquer endereço, e só ela.
async fn save_config(
    Extract(state): Extract<Shared>,
    Path((_, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let mut state = state.lock().unwrap();
    let Some(tunnel) = state.tunnels.iter_mut().find(|t| t.id == id) else {
        return no_tunnel();
    };
    let rules = body["config"]["ingress"].as_array().cloned().unwrap_or_default();
    let open = |rule: &Value| rule.get("hostname").is_none() && rule.get("path").is_none();
    if rules.iter().position(open) != rules.len().checked_sub(1) {
        return fail(400, 1056, "The last ingress rule must match all URLs");
    }
    tunnel.config = body["config"].clone();
    ok(config_json(tunnel))
}

async fn list_zones(Extract(state): Extract<Shared>, Query(query): Params) -> Response {
    let state = state.lock().unwrap();
    let wanted = query.get("account.id");
    let zones = state.zones.iter().filter(|z| wanted.is_none_or(|id| *id == z.account));
    let zones = zones.map(|z| {
        json!({ "id": z.id, "name": z.name, "status": "active", "account": { "id": z.account },
                "permissions": z.permissions })
    });
    page(zones.collect(), &query, state.page_cap.min(50))
}

async fn list_records(Extract(state): Extract<Shared>, Path(zone): Path<String>, Query(query): Params) -> Response {
    let state = state.lock().unwrap();
    let name = query.get("name");
    let found = state.records.iter().filter(|(z, r)| *z == zone && name.is_none_or(|n| r["name"] == **n));
    page(found.map(|(_, r)| r.clone()).collect(), &query, state.page_cap)
}

/// Um CNAME não convive com A, AAAA nem outro CNAME no mesmo nome.
fn insert(records: &mut Vec<(String, Value)>, zone: &str, mut record: Value, id: String) -> Result<Value, Response> {
    let address = |r: &Value| matches!(r["type"].as_str(), Some("A" | "AAAA" | "CNAME"));
    let mut same = records.iter().filter(|(_, r)| r["name"] == record["name"] && address(r));
    if address(&record) && same.any(|(_, r)| r["type"] == "CNAME" || record["type"] == "CNAME") {
        return Err(fail(400, 81053, "An A, AAAA, or CNAME record with that host already exists."));
    }
    record["id"] = json!(id);
    records.push((zone.to_owned(), record.clone()));
    Ok(record)
}

async fn create_record(Extract(state): Extract<Shared>, Path(zone): Path<String>, Json(body): Json<Value>) -> Response {
    let mut state = state.lock().unwrap();
    state.serial += 1;
    let id = format!("rec{}", state.serial);
    insert(&mut state.records, &zone, body, id).map_or_else(|refused| refused, ok)
}

async fn edit_record(
    Extract(state): Extract<Shared>,
    Path((_, id)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let mut state = state.lock().unwrap();
    let Some((_, record)) = state.records.iter_mut().find(|(_, r)| r["id"] == id) else {
        return fail(404, 81044, "Record does not exist.");
    };
    for (key, value) in body.as_object().into_iter().flatten() {
        record[key] = value.clone();
    }
    ok(record.clone())
}

async fn delete_record(Extract(state): Extract<Shared>, Path((_, id)): Path<(String, String)>) -> Response {
    let mut state = state.lock().unwrap();
    let Some(at) = state.records.iter().position(|(_, r)| r["id"] == id) else {
        return fail(404, 81044, "Record does not exist.");
    };
    state.records.remove(at);
    ok(json!({ "id": id }))
}

/// Apaga e cria em uma transação: ou tudo vale, ou nada muda.
async fn batch(Extract(state): Extract<Shared>, Path(zone): Path<String>, Json(body): Json<Value>) -> Response {
    let mut state = state.lock().unwrap();
    let mut records = state.records.clone();
    let list = |key: &str| body[key].as_array().cloned().unwrap_or_default();
    for gone in list("deletes") {
        let Some(at) = records.iter().position(|(_, r)| r["id"] == gone["id"]) else {
            return fail(404, 81044, "Record does not exist.");
        };
        records.remove(at);
    }
    for new in list("posts") {
        state.serial += 1;
        if let Err(refused) = insert(&mut records, &zone, new, format!("rec{}", state.serial)) {
            return refused;
        }
    }
    state.records = records;
    ok(json!({}))
}
