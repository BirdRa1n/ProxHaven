#![allow(dead_code)]

use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use helper::Config;
use protocol::{HelperClient, Request, Response, TicketWire};
use pve_client::{Login, PveClient, Secret};
use pve_mock::{MockPve, PASSWORD};
use tempfile::TempDir;

pub struct Fixture {
    pub dir: TempDir,
    pub mock: MockPve,
    pub socket: PathBuf,
    pub client: HelperClient,
}

pub async fn start(change: impl FnOnce(&mut Config)) -> Fixture {
    let mock = MockPve::start().await;
    let dir = tempfile::tempdir().unwrap();
    let cert = dir.path().join("pve-ssl.pem");
    std::fs::write(&cert, pem(&mock.leaf_der())).unwrap();
    let work_dir = dir.path().join("work");
    std::fs::create_dir(&work_dir).unwrap();
    let socket = dir.path().join("helper.sock");
    let mut config = Config {
        socket: socket.clone(),
        allowed_uid: std::fs::metadata(dir.path()).unwrap().uid(),
        pve_url: mock.url(),
        certificates: vec![dir.path().join("pveproxy-ssl.pem"), cert],
        legacy_db: dir.path().join("data.db"),
        nat_command: vec!["/usr/bin/true".into()],
        work_dir,
    };
    change(&mut config);
    let listener = helper::bind(&config).unwrap();
    tokio::spawn(helper::serve(listener, config));
    Fixture { client: HelperClient::new(socket.clone()), dir, mock, socket }
}

impl Fixture {
    pub async fn auth(&self, user: &str) -> TicketWire {
        let pve = PveClient::new(self.mock.url(), self.mock.leaf_der()).unwrap();
        let Login::Done(ticket) = pve.login(user, "pve", &Secret::new(PASSWORD)).await.unwrap() else {
            panic!("segundo fator inesperado");
        };
        let (secret, csrf) = ticket.secrets();
        TicketWire { userid: ticket.userid.clone(), ticket: secret.expose().into(), csrf: csrf.expose().into() }
    }

    pub async fn legacy(&self, user: &str) -> Response {
        self.client.call(Request::LegacySnapshot { auth: self.auth(user).await }).await.unwrap()
    }
}

pub fn pem(der: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in der.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | u32::from(*chunk.get(i).unwrap_or(&0)));
        for i in 0..4 {
            text.push(if i <= chunk.len() { TABLE[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    let lines: Vec<&str> = text.as_bytes().chunks(64).map(|l| std::str::from_utf8(l).unwrap()).collect();
    format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"))
}
