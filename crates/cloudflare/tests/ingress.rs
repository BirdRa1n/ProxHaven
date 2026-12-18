use cloudflare::{CfError, Ingress};
use network::{Hostname, PortNumber};
use protocol::network::{Scheme, Service};
use serde_json::{Value, json};

fn host(text: &str) -> Hostname {
    Hostname::try_from(text.to_owned()).unwrap()
}

fn service(port: u16) -> Service {
    Service { scheme: Scheme::Http, host: host("192.0.2.10"), port: PortNumber::new(port).unwrap() }
}

fn ingress(rules: Value) -> Ingress {
    Ingress::from_config(json!({ "ingress": rules })).unwrap()
}

fn rules(ingress: &Ingress) -> &Value {
    &ingress.config()["ingress"]
}

#[test]
fn first_route_adds_the_final_rule() {
    for empty in [Value::Null, json!({}), json!({ "ingress": null }), json!({ "ingress": [] })] {
        let mut ingress = Ingress::from_config(empty).unwrap();
        assert!(ingress.set(&host("app.example.com"), &service(80)));
        let expected = json!([
            { "hostname": "app.example.com", "service": "http://192.0.2.10:80" },
            { "service": "http_status:404" },
        ]);
        assert_eq!(rules(&ingress), &expected);
    }
}

#[test]
fn only_the_requested_entry_changes() {
    let original = json!({
        "ingress": [
            { "hostname": "outro.example.com", "service": "unix:/run/x.sock", "novidade": { "a": 1 } },
            { "hostname": "app.example.com", "service": "http://192.0.2.9:80",
              "originRequest": { "noTLSVerify": true, "futuro": [1, 2] } },
            { "service": "http_status:404" },
        ],
        "warp-routing": { "enabled": true },
        "originRequest": { "connectTimeout": 30 },
        "opcaoNova": "x",
    });
    let mut ingress = Ingress::from_config(original.clone()).unwrap();
    assert!(ingress.set(&host("App.Example.com"), &service(8080)));
    let mut expected = original;
    expected["ingress"][1]["service"] = json!("http://192.0.2.10:8080");
    assert_eq!(ingress.config(), &expected);
    assert!(!ingress.set(&host("app.example.com"), &service(8080)), "repetir não muda nada");
}

#[test]
fn another_final_rule_is_kept() {
    let mut ingress = ingress(json!([{ "service": "http://192.0.2.1:80", "originRequest": { "x": 1 } }]));
    ingress.set(&host("app.example.com"), &service(80));
    assert_eq!(rules(&ingress)[1], json!({ "service": "http://192.0.2.1:80", "originRequest": { "x": 1 } }));
    assert_eq!(rules(&ingress).as_array().unwrap().len(), 2);
}

#[test]
fn new_entry_comes_before_a_wildcard_that_would_hide_it() {
    let mut ingress = ingress(json!([
        { "hostname": "www.example.com", "service": "http://192.0.2.1:80" },
        { "hostname": "*.example.com", "service": "http://192.0.2.2:80" },
        { "service": "http_status:404" },
    ]));
    ingress.set(&host("app.example.com"), &service(80));
    assert_eq!(rules(&ingress)[1]["hostname"], "app.example.com");
    assert!(ingress.entries().iter().all(|e| !e.shadowed));
}

#[test]
fn entries_with_a_path_are_left_alone() {
    let with_path = json!({ "hostname": "app.example.com", "path": "^/api", "service": "http://192.0.2.1:80" });
    let mut ingress = ingress(json!([with_path, { "service": "http_status:404" }]));
    ingress.set(&host("app.example.com"), &service(80));
    assert_eq!(rules(&ingress).as_array().unwrap().len(), 3);
    assert_eq!(rules(&ingress)[0], with_path);
    assert!(!ingress.entries()[1].shadowed, "o caminho não cobre o endereço todo");
    assert!(ingress.remove(&host("app.example.com")));
    assert_eq!(rules(&ingress), &json!([with_path, { "service": "http_status:404" }]));
}

#[test]
fn remove_takes_the_repeated_entries_and_nothing_else() {
    let other = json!({ "hostname": "outro.example.com", "service": "http://192.0.2.1:80", "novidade": true });
    let mut ingress = ingress(json!([
        { "hostname": "app.example.com", "service": "http://192.0.2.1:80" },
        other,
        { "hostname": "app.example.com", "service": "http://192.0.2.2:80" },
        { "service": "http_status:404" },
    ]));
    assert!(ingress.remove(&host("app.example.com")));
    assert_eq!(rules(&ingress), &json!([other, { "service": "http_status:404" }]));
    assert!(!ingress.remove(&host("app.example.com")));
}

#[test]
fn repeated_and_covered_entries_are_shadowed() {
    let ingress = ingress(json!([
        { "hostname": "app.example.com", "service": "http://192.0.2.1:80" },
        { "hostname": "APP.example.com", "service": "http://192.0.2.2:80" },
        { "hostname": "*.example.com", "service": "http://192.0.2.3:80" },
        { "hostname": "tarde.example.com", "service": "http://192.0.2.4:80" },
        { "hostname": "example.com", "service": "http://192.0.2.5:80" },
        { "service": "http_status:404" },
    ]));
    let shadowed: Vec<_> = ingress.entries().iter().map(|e| e.shadowed).collect();
    assert_eq!(shadowed, [false, true, false, true, false], "a regra final não é um endereço");
}

#[test]
fn unknown_shape_is_refused() {
    for config in [json!([]), json!({ "ingress": "x" })] {
        assert!(matches!(Ingress::from_config(config), Err(CfError::Api(_))));
    }
}
