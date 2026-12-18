mod common;

use std::os::unix::fs::PermissionsExt;

use axum::http::{StatusCode, header};
use common::start;
use web::Config;

#[tokio::test]
async fn security_headers() {
    let fx = start().await;
    for path in ["/", "/api/auth/me"] {
        let headers = fx.browser().get(path).await.headers;
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(csp.contains("default-src 'self'") && csp.contains("frame-ancestors 'none'"), "{csp}");
        assert!(!csp.contains("script-src") && !csp.contains("http"), "nada de scripts externos ou embutidos: {csp}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    }
    let headers = fx.browser().get("/api/auth/me").await.headers;
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn unknown_api_route_is_json_404() {
    let fx = start().await;
    for path in ["/api/nada", "/api", "/api/"] {
        let reply = fx.browser().get(path).await;
        assert_eq!((reply.status, reply.code()), (StatusCode::NOT_FOUND, "not_found"), "{path}");
    }
}

#[tokio::test]
async fn missing_asset_is_not_the_home_page() {
    let fx = start().await;
    assert_eq!(fx.browser().get("/assets/nada.js").await.status, StatusCode::NOT_FOUND);
}

#[test]
fn generated_key_is_private() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config { data_dir: dir.path().join("data"), ..Config::default() };
    let first = web::tls::load_or_create(&config).unwrap();
    let key = dir.path().join("data/tls/key.pem");
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    let again = web::tls::load_or_create(&config).unwrap();
    assert_eq!(first.0, again.0, "o certificado é reaproveitado");
}

#[test]
fn missing_custom_certificate_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        data_dir: dir.path().into(),
        tls_cert: Some(dir.path().join("meu.pem")),
        tls_key: Some(dir.path().join("minha.key")),
        ..Config::default()
    };
    assert!(web::tls::load_or_create(&config).is_err());
}

#[test]
fn config_has_safe_defaults() {
    let config: Config = "listen = \"192.0.2.10:8787\"".parse().unwrap();
    assert_eq!(config.listen.to_string(), "192.0.2.10:8787");
    assert_eq!(config.pve_url.as_str(), "https://127.0.0.1:8006/");
    assert_eq!(Config::default().listen.to_string(), "127.0.0.1:8787", "nunca todas as interfaces sem aviso");
    assert!("insecure = true".parse::<Config>().is_err(), "opções desconhecidas são recusadas");
}
