use protocol::network::{NetErrorCode, NetOp, NetworkRequest, SecretText};
use serde_json::{Value, json};

fn parse(op: Value) -> Result<NetworkRequest, serde_json::Error> {
    serde_json::from_value(json!({ "revision": 3, "op": op }))
}

#[test]
fn forward_request_has_the_documented_shape() {
    let forward = json!({ "id": null, "vps": 1, "port": 7777, "protocol": "both", "target": { "kind": "guest", "vmid": 201 },
        "target_port": 7777, "path": null, "description": "Jogo", "enabled": true });
    let request = parse(json!({ "op": "save_forward", "forward": forward })).unwrap();
    assert_eq!(serde_json::to_value(&request).unwrap()["op"]["forward"], forward);
}

#[test]
fn unknown_operations_and_fields_are_refused() {
    for op in [
        json!({ "op": "run", "command": "id" }),
        json!({ "op": "remove_forward", "id": 1, "extra": true }),
        json!({ "op": "remove_forward", "id": "1; id" }),
        json!({ "op": "take", "place": { "kind": "vps", "id": 1, "path": "/etc" } }),
        json!({ "op": "add_vps", "name": "a", "host": "-oProxyCommand=id", "port": 22, "user": "root", "key": "k" }),
        json!({ "op": "save_route", "route": { "tunnel": 1, "host": "a b", "replace_dns": false,
            "service": { "scheme": "http", "host": "localhost", "port": 80 } } }),
    ] {
        assert!(parse(op.clone()).is_err(), "{op}");
    }
}

#[test]
fn secrets_do_not_show_in_debug() {
    let op = NetOp::AddAccount {
        name: "a".to_owned().try_into().unwrap(),
        account: "b".into(),
        token: SecretText("segredo".into()),
    };
    assert!(!format!("{op:?}").contains("segredo"));
}

#[test]
fn api_codes_match_the_wire_names() {
    let codes =
        [NetErrorCode::Stale, NetErrorCode::PortInUse, NetErrorCode::HostKeyChanged, NetErrorCode::DnsElsewhere];
    for code in codes {
        let wire = serde_json::to_value(code).unwrap();
        assert_eq!(code.api_code(), format!("network.{}", wire.as_str().unwrap()));
    }
}

#[test]
fn the_panel_waits_longer_than_the_slowest_change() {
    use std::time::Duration;
    let limit = |op| parse(op).unwrap().op.time_limit();
    assert_eq!(limit(json!({ "op": "show" })), Duration::from_secs(30));
    // Soma dos prazos do helper ao tirar uma VPS que parou de responder no meio.
    let slowest = Duration::from_secs(450);
    for op in [json!({ "op": "remove_vps", "id": 1, "forwards": [] }), json!({ "op": "install_wireguard", "id": 1 })] {
        assert!(limit(op.clone()) > slowest, "{op}");
    }
}
