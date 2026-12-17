//! Fica sozinho neste arquivo porque captura os registros do processo inteiro.

mod common;

use std::io;
use std::sync::{Arc, Mutex};

use common::start;
use pve_mock::PASSWORD;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn logs_have_no_password() {
    let logs = Captured::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("web=trace,pve_client=trace,helper=trace,reqwest=trace")
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let fx = start().await;
    fx.browser().login("admin", "SENTINELA-SENHA").await;
    fx.login("admin").await.get("/api/auth/me").await;
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();
    assert!(text.contains("admin@pve"), "a tentativa deve ser registrada: {text}");
    assert!(!text.contains("SENTINELA") && !text.contains(PASSWORD) && !text.contains("segredo"), "{text}");
}
