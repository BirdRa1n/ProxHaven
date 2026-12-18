mod common;

use cf_mock::{Access, LOCAL_TUNNEL, MockCloudflare, TUNNEL};
use cloudflare::{CfError, RouteChange};
use common::{connect, host, http};
use protocol::network::{DnsState, Grant, Scheme};
use serde_json::json;

const HOST: &str = "app.example.com";

fn target() -> String {
    format!("{TUNNEL}.cfargotunnel.com")
}

fn done(dns: DnsState) -> Result<RouteChange, CfError> {
    Ok(RouteChange { dns, dns_error: None })
}

fn hosts(mock: &MockCloudflare) -> Vec<String> {
    let rules = mock.state().tunnel(TUNNEL).config["ingress"].as_array().cloned().unwrap_or_default();
    rules.iter().map(|r| r["hostname"].as_str().unwrap_or("*").to_owned()).collect()
}

#[tokio::test]
async fn save_creates_route_and_record_once() {
    let (mock, client) = connect().await;
    let (app, service) = (host(HOST), http("192.0.2.10", 80));
    assert_eq!(client.save_route(TUNNEL, &app, &service, false).await, done(DnsState::Ok));
    assert_eq!(hosts(&mock), [HOST, "*"]);
    assert_eq!(mock.state().dns(HOST), [format!("CNAME {}", target())]);
    assert_eq!(mock.state().records[0].1["proxied"], true);

    mock.clear_calls();
    assert_eq!(client.save_route(TUNNEL, &app, &service, false).await, done(DnsState::Ok));
    assert!(mock.writes().is_empty(), "{:?}", mock.writes());
}

#[tokio::test]
async fn record_elsewhere_needs_confirmation() {
    let (mock, client) = connect().await;
    mock.state().add_record("example.com", "A", HOST, "203.0.113.7");
    mock.state().add_record("example.com", "AAAA", HOST, "2001:db8::7");
    mock.state().add_record("example.com", "TXT", HOST, "verificacao");
    mock.state().add_record("example.com", "A", "outro.example.com", "203.0.113.8");
    let (app, service) = (host(HOST), http("192.0.2.10", 80));

    let refused = client.save_route(TUNNEL, &app, &service, false).await;
    assert_eq!(refused, Err(CfError::DnsElsewhere { to: "203.0.113.7, 2001:db8::7".into() }));
    assert!(mock.writes().is_empty(), "nada muda sem confirmação");

    assert_eq!(client.save_route(TUNNEL, &app, &service, true).await, done(DnsState::Ok));
    assert_eq!(mock.state().dns(HOST), ["TXT verificacao".to_owned(), format!("CNAME {}", target())]);
    assert_eq!(mock.state().dns("outro.example.com"), ["A 203.0.113.8"]);
}

#[tokio::test]
async fn other_tunnel_counts_as_elsewhere() {
    let (mock, client) = connect().await;
    let other = format!("{LOCAL_TUNNEL}.cfargotunnel.com");
    mock.state().add_record("example.com", "CNAME", HOST, &other);
    let refused = client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await;
    assert_eq!(refused, Err(CfError::DnsElsewhere { to: other }));
}

#[tokio::test]
async fn record_without_proxy_is_fixed() {
    let (mock, client) = connect().await;
    mock.state().add_record("example.com", "CNAME", HOST, &target());
    mock.state().records[0].1["proxied"] = json!(false);
    mock.state().records[0].1["comment"] = json!("meu");
    assert_eq!(client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await, done(DnsState::Ok));
    let record = mock.state().records[0].1.clone();
    assert_eq!((&record["proxied"], &record["comment"]), (&json!(true), &json!("meu")));
}

#[tokio::test]
async fn token_without_dns_still_saves_the_route() {
    let (mock, client) = connect().await;
    let (app, service) = (host(HOST), http("192.0.2.10", 80));
    let denied = Some(CfError::Denied(Grant::Dns));
    for (access, dns) in [(Access::None, DnsState::Unknown), (Access::Read, DnsState::Missing)] {
        mock.state().dns_access = access;
        let expected = RouteChange { dns, dns_error: denied.clone() };
        assert_eq!(client.save_route(TUNNEL, &app, &service, false).await, Ok(expected), "{access:?}");
        assert_eq!(hosts(&mock), [HOST, "*"]);
    }
    mock.state().dns_access = Access::Write;
    assert_eq!(client.save_route(TUNNEL, &app, &service, false).await, done(DnsState::Ok));
    assert_eq!(hosts(&mock), [HOST, "*"], "repetir não duplica");
    assert_eq!(mock.state().dns(HOST).len(), 1);
}

#[tokio::test]
async fn dns_failure_after_the_tunnel_is_reported() {
    let (mock, client) = connect().await;
    mock.state().reply("POST /zones", 429, "");
    let change = client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await;
    assert_eq!(change, Ok(RouteChange { dns: DnsState::Missing, dns_error: Some(CfError::Limited) }));
    assert_eq!(hosts(&mock), [HOST, "*"]);
}

#[tokio::test]
async fn unread_dns_stops_before_the_tunnel() {
    let (mock, client) = connect().await;
    mock.state().reply("GET /zones", 503, "");
    let result = client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await;
    assert_eq!(result, Err(CfError::Unreachable));
    assert!(mock.writes().is_empty());
}

#[tokio::test]
async fn unknown_domain_is_reported() {
    let (_mock, client) = connect().await;
    let change = client.save_route(TUNNEL, &host("a.example.org"), &http("192.0.2.10", 80), false).await;
    assert_eq!(change, Ok(RouteChange { dns: DnsState::Unknown, dns_error: Some(CfError::ZoneNotFound) }));
}

#[tokio::test]
async fn tunnel_failure_leaves_dns_alone() {
    let (mock, client) = connect().await;
    mock.state().tunnel_access = Access::Read;
    let result = client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await;
    assert_eq!(result, Err(CfError::Denied(Grant::Tunnels)));
    assert!(mock.state().records.is_empty());
}

#[tokio::test]
async fn tunnel_configured_by_file_is_never_written() {
    let (mock, client) = connect().await;
    let saved = client.save_route(LOCAL_TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await;
    assert_eq!(saved, Err(CfError::LocalConfig));
    assert_eq!(client.remove_route(LOCAL_TUNNEL, &host(HOST)).await, Err(CfError::LocalConfig));
    assert!(mock.writes().is_empty());
}

#[tokio::test]
async fn remove_takes_route_and_record() {
    let (mock, client) = connect().await;
    let app = host(HOST);
    client.save_route(TUNNEL, &app, &http("192.0.2.10", 80), false).await.unwrap();
    client.save_route(TUNNEL, &host("b.example.com"), &http("192.0.2.11", 80), false).await.unwrap();
    assert_eq!(client.remove_route(TUNNEL, &app).await, done(DnsState::Missing));
    assert_eq!(hosts(&mock), ["b.example.com", "*"]);
    assert!(mock.state().dns(HOST).is_empty());
    assert_eq!(mock.state().dns("b.example.com").len(), 1);
    assert_eq!(client.remove_route(TUNNEL, &app).await, done(DnsState::Missing), "repetir é seguro");
}

#[tokio::test]
async fn remove_keeps_a_record_that_points_elsewhere() {
    let (mock, client) = connect().await;
    let app = host(HOST);
    client.save_route(TUNNEL, &app, &http("192.0.2.10", 80), false).await.unwrap();
    mock.state().records.clear();
    mock.state().add_record("example.com", "A", HOST, "203.0.113.7");
    let kept = DnsState::Elsewhere { to: "203.0.113.7".into() };
    assert_eq!(client.remove_route(TUNNEL, &app).await, done(kept));
    assert_eq!(mock.state().dns(HOST), ["A 203.0.113.7"]);
}

#[tokio::test]
async fn remove_can_be_repeated_after_a_dns_failure() {
    let (mock, client) = connect().await;
    let app = host(HOST);
    client.save_route(TUNNEL, &app, &http("192.0.2.10", 80), false).await.unwrap();
    mock.state().dns_access = Access::Read;
    let change = client.remove_route(TUNNEL, &app).await;
    assert_eq!(change, Ok(RouteChange { dns: DnsState::Ok, dns_error: Some(CfError::Denied(Grant::Dns)) }));
    assert_eq!(hosts(&mock), ["*"]);
    mock.state().dns_access = Access::Write;
    assert_eq!(client.remove_route(TUNNEL, &app).await, done(DnsState::Missing));
    assert!(mock.state().records.is_empty());
}

#[tokio::test]
async fn remove_keeps_the_record_while_a_path_uses_it() {
    let (mock, client) = connect().await;
    mock.state().tunnel(TUNNEL).config = json!({ "ingress": [
        { "hostname": HOST, "path": "^/api", "service": "http://192.0.2.1:80" },
        { "hostname": HOST, "service": "http://192.0.2.2:80" },
        { "service": "http_status:404" },
    ] });
    mock.state().add_record("example.com", "CNAME", HOST, &target());
    assert_eq!(client.remove_route(TUNNEL, &host(HOST)).await, done(DnsState::Ok));
    assert_eq!(hosts(&mock), [HOST, "*"]);
    assert_eq!(mock.state().dns(HOST).len(), 1);
}

#[tokio::test]
async fn view_describes_every_route() {
    let (mock, client) = connect().await;
    mock.state().add_zone("example.com.br");
    mock.state().tunnel(TUNNEL).config = json!({ "ingress": [
        { "hostname": "ok.example.com", "service": "https://192.0.2.1:8443" },
        { "hostname": "ok.example.com", "service": "http://192.0.2.2" },
        { "hostname": "falta.example.com", "service": "ssh://maquina.example.com:22" },
        { "hostname": "fora.example.com.br", "service": "unix:/run/x.sock" },
        { "hostname": "sem-zona.example.org", "service": "http://192.0.2.3:80/caminho" },
        { "hostname": "ok.example.com", "path": "/api", "service": "tcp://192.0.2.4:5432" },
        { "service": "http_status:404" },
    ] });
    mock.state().add_record("example.com", "CNAME", "ok.example.com", &target());
    mock.state().add_record("example.com.br", "A", "fora.example.com.br", "203.0.113.7");
    mock.state().page_cap = 1;

    let views = client.route_views(TUNNEL, &[host("OK.example.com")]).await.unwrap();
    let seen: Vec<_> = views.iter().map(|v| (v.host.as_str(), v.dns.clone(), v.outside, v.shadowed)).collect();
    let elsewhere = DnsState::Elsewhere { to: "203.0.113.7".into() };
    assert_eq!(
        seen,
        [
            ("ok.example.com", DnsState::Ok, false, false),
            ("ok.example.com", DnsState::Ok, false, true),
            ("falta.example.com", DnsState::Missing, true, false),
            ("fora.example.com.br", elsewhere, true, false),
            ("sem-zona.example.org", DnsState::Unknown, true, false),
            ("ok.example.com/api", DnsState::Ok, true, true),
        ]
    );
    let service = views[0].editable.as_ref().unwrap();
    assert_eq!((service.scheme, service.host.as_str(), service.port.get()), (Scheme::Https, "192.0.2.1", 8443));
    assert_eq!(views[1].editable, Some(http("192.0.2.2", 80)), "porta padrão do esquema");
    assert_eq!(views[2].editable.as_ref().unwrap().scheme, Scheme::Ssh);
    assert_eq!(views[3].service, "unix:/run/x.sock");
    assert!(views[3..].iter().all(|v| v.editable.is_none()), "o painel não sabe editar estes");
}

#[tokio::test]
async fn view_works_without_dns_access() {
    let (mock, client) = connect().await;
    client.save_route(TUNNEL, &host(HOST), &http("192.0.2.10", 80), false).await.unwrap();
    mock.state().dns_access = Access::None;
    let views = client.route_views(TUNNEL, &[]).await.unwrap();
    assert_eq!((views.len(), &views[0].dns), (1, &DnsState::Unknown));
}

#[tokio::test]
async fn empty_tunnel_has_no_routes() {
    let (mock, client) = connect().await;
    assert_eq!(client.route_views(TUNNEL, &[]).await, Ok(vec![]));
    assert_eq!(mock.calls().len(), 1, "sem rotas, não consulta o DNS");
}
