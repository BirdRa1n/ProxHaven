mod common;

use cf_mock::{ACCOUNT, Access, LOCAL_TUNNEL, MockCloudflare, TOKEN, TUNNEL};
use cloudflare::{CfError, Cloudflare, OFFICIAL_URL};
use common::{connect, host};
use network::Name;
use protocol::network::{Grant, TunnelState};
use pve_client::Secret;
use serde_json::json;
use url::Url;

fn client(url: &str, account: &str, token: &str) -> Result<Cloudflare, CfError> {
    Cloudflare::new(Url::parse(url).unwrap(), account, Secret::new(token))
}

#[test]
fn https_is_required_outside_this_computer() {
    assert!(client(OFFICIAL_URL, ACCOUNT, TOKEN).is_ok());
    assert!(client("http://127.0.0.1:9/client/v4", ACCOUNT, TOKEN).is_ok());
    for url in ["http://api.example.com/client/v4", "http://localhost/", "http://192.0.2.1/", "ftp://127.0.0.1/"] {
        assert!(matches!(client(url, ACCOUNT, TOKEN), Err(CfError::Invalid(_))), "{url}");
    }
}

#[test]
fn malformed_account_and_token_are_refused() {
    for account in ["", "..", "a/b", "a?b"] {
        assert!(matches!(client(OFFICIAL_URL, account, TOKEN), Err(CfError::Invalid(_))), "{account}");
    }
    for token in ["", "a\nb", "a b", "é"] {
        assert!(matches!(client(OFFICIAL_URL, ACCOUNT, token), Err(CfError::Invalid(_))), "{token}");
    }
}

#[tokio::test]
async fn malformed_tunnel_never_reaches_the_api() {
    let (mock, client) = connect().await;
    for id in ["", "..", "a/b", "xyz"] {
        assert!(matches!(client.delete_tunnel(id).await, Err(CfError::Invalid(_))), "{id}");
    }
    assert!(mock.calls().is_empty());
}

#[tokio::test]
async fn grants_are_checked() {
    use Access::{None, Read, Write};
    let (mock, client) = connect().await;
    for (tunnels, dns, missing) in [
        (Write, Write, vec![]),
        (Write, None, vec![Grant::Dns]),
        (None, Write, vec![Grant::Tunnels]),
        (Read, Write, vec![Grant::Tunnels]),
        (None, None, vec![Grant::Tunnels, Grant::Dns]),
    ] {
        (mock.state().tunnel_access, mock.state().dns_access) = (tunnels, dns);
        assert_eq!(client.missing_grants().await, Ok(missing), "{tunnels:?} {dns:?}");
    }
    assert!(mock.writes().is_empty(), "conferir não altera nada");
}

#[tokio::test]
async fn read_only_dns_is_missing_when_the_api_says_so() {
    let (mock, client) = connect().await;
    mock.state().zones[0].permissions = vec!["#zone:read".into(), "#dns_records:read".into()];
    assert_eq!(client.missing_grants().await, Ok(vec![Grant::Dns]));
    mock.state().zones[0].permissions.push("#dns_records:edit".into());
    assert_eq!(client.missing_grants().await, Ok(vec![]));
}

#[tokio::test]
async fn token_without_any_zone_lacks_dns() {
    let (mock, client) = connect().await;
    mock.state().zones.clear();
    assert_eq!(client.missing_grants().await, Ok(vec![Grant::Dns]));
}

#[tokio::test]
async fn tunnels_have_state() {
    let (_mock, client) = connect().await;
    let tunnels = client.tunnels().await.unwrap();
    let seen: Vec<_> = tunnels.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.state, t.remote)).collect();
    assert_eq!(
        seen,
        [(TUNNEL, "web-demo", TunnelState::Healthy, true), (LOCAL_TUNNEL, "por-arquivo", TunnelState::Down, false)]
    );
}

#[tokio::test]
async fn unknown_tunnel_state_is_accepted() {
    let (mock, client) = connect().await;
    mock.state().tunnel(TUNNEL).status = "novo".into();
    assert_eq!(client.tunnel(TUNNEL).await.unwrap().state, TunnelState::Unknown);
}

#[tokio::test]
async fn every_page_is_read() {
    let (mock, client) = connect().await;
    let mut first = mock.state().tunnels[0].clone();
    for n in 0..5 {
        first.name = format!("t{n}");
        mock.state().tunnels.push(first.clone());
    }
    mock.state().page_cap = 3;
    assert_eq!(client.tunnels().await.unwrap().len(), 7);
    let pages = mock.calls();
    assert_eq!(pages.len(), 3, "{pages:?}");
    assert!(pages.iter().all(|call| call.contains("is_deleted=false")));
}

#[tokio::test]
async fn endless_pagination_is_an_error() {
    let (mock, client) = connect().await;
    let body = json!({ "success": true, "result": [{ "id": TUNNEL, "name": "x", "status": "down" }],
                       "result_info": { "page": 1, "per_page": 1, "total_count": 1_000_000 } });
    mock.state().reply("GET ", 200, &body.to_string());
    assert!(matches!(client.tunnels().await, Err(CfError::Api(_))));
}

#[tokio::test]
async fn tunnel_is_created_with_remote_config_and_deleted() {
    let (mock, client) = connect().await;
    let name = Name::try_from("novo".to_owned()).unwrap();
    let tunnel = client.create_tunnel(&name).await.unwrap();
    assert_eq!((tunnel.name.as_str(), tunnel.state, tunnel.remote), ("novo", TunnelState::Inactive, true));
    let token = client.tunnel_token(&tunnel.id).await.unwrap();
    assert_eq!(token.expose(), "segredo-de-novo");
    assert_eq!(format!("{token:?}"), "***");
    client.delete_tunnel(&tunnel.id).await.unwrap();
    assert_eq!(mock.state().tunnels.len(), 2);
    assert_eq!(client.delete_tunnel(&tunnel.id).await, Err(CfError::NotFound));
}

#[tokio::test]
async fn refusal_of_the_api_is_explained() {
    let (_mock, client) = connect().await;
    let Err(CfError::Api(message)) = client.delete_tunnel(TUNNEL).await else { panic!("deveria recusar") };
    assert!(message.contains("active connections") && message.contains("1022"), "{message}");
}

#[tokio::test]
async fn failures_are_classified() {
    let (mock, client) = connect().await;
    for (status, body, expected) in [
        (429, "", CfError::Limited),
        (401, "{}", CfError::Denied(Grant::Tunnels)),
        (
            400,
            r#"{"success":false,"errors":[{"code":6003,"message":"Invalid request headers"}]}"#,
            CfError::Denied(Grant::Tunnels),
        ),
        (502, "<html>Bad gateway</html>", CfError::Unreachable),
        (522, "", CfError::Unreachable),
    ] {
        mock.state().canned.clear();
        mock.state().reply("GET ", status, body);
        assert_eq!(client.tunnels().await, Err(expected), "{status}");
    }
    for (status, body) in [
        (200, "<html>login</html>"),
        (200, r#"{"success":true,"result":null}"#),
        (200, r#"{"success":false,"errors":[{"code":1,"message":"x"}],"result":[]}"#),
        (500, "<html>erro</html>"),
    ] {
        mock.state().canned.clear();
        mock.state().reply("GET ", status, body);
        let result = client.tunnels().await;
        assert!(matches!(result, Err(CfError::Api(_))), "{status} {body}: {result:?}");
    }
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let (mock, client) = connect().await;
    mock.state().reply("cfd_tunnel", 302, "");
    assert!(matches!(client.tunnels().await, Err(CfError::Api(_))));
    assert_eq!(mock.calls().len(), 1);
}

#[tokio::test]
async fn stopped_server_is_unreachable() {
    let (mock, client) = connect().await;
    mock.stop();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(client.tunnels().await, Err(CfError::Unreachable));
}

#[tokio::test]
async fn token_never_appears() {
    let mock = MockCloudflare::start().await;
    let token = "outro-token-secreto";
    let client = Cloudflare::new(mock.url(), ACCOUNT, Secret::new(token)).unwrap();
    let refused = client.tunnels().await.unwrap_err();
    assert_eq!(refused, CfError::Denied(Grant::Tunnels));
    mock.state().reply(
        "GET ",
        400,
        &json!({ "success": false, "errors": [{ "code": 1, "message": format!("bad header Bearer {token}") }] })
            .to_string(),
    );
    let echoed = client.tunnels().await.unwrap_err();
    for text in [format!("{client:?}"), format!("{refused:?} {refused}"), format!("{echoed:?} {echoed}")] {
        assert!(!text.contains(token), "{text}");
    }
}

#[tokio::test]
async fn zone_is_the_longest_suffix() {
    let (mock, client) = connect().await;
    for name in ["example.com.br", "lab.example.com.br", "com.br", "ample.com.br"] {
        mock.state().add_zone(name);
    }
    mock.state().page_cap = 2;
    for (name, zone) in [
        ("a.example.com.br", "example.com.br"),
        ("example.com.br", "example.com.br"),
        ("A.Lab.Example.com.br", "lab.example.com.br"),
        ("x.y.example.com", "example.com"),
    ] {
        assert_eq!(client.zone(&host(name)).await.unwrap().name, zone, "{name}");
    }
    assert_eq!(client.zone(&host("a.example.org")).await, Err(CfError::ZoneNotFound));
}

#[tokio::test]
async fn zones_of_other_accounts_do_not_count() {
    let (mock, client) = connect().await;
    mock.state().add_zone("example.org");
    mock.state().zones[1].account = "outra".into();
    assert_eq!(client.zone(&host("a.example.org")).await, Err(CfError::ZoneNotFound));
}
