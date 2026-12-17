use cf_mock::{ACCOUNT, MockCloudflare, TOKEN};
use cloudflare::Cloudflare;
use network::{Hostname, PortNumber};
use protocol::network::{Scheme, Service};
use pve_client::Secret;

pub async fn connect() -> (MockCloudflare, Cloudflare) {
    let mock = MockCloudflare::start().await;
    let client = Cloudflare::new(mock.url(), ACCOUNT, Secret::new(TOKEN)).unwrap();
    (mock, client)
}

pub fn host(text: &str) -> Hostname {
    Hostname::try_from(text.to_owned()).unwrap()
}

#[allow(dead_code)]
pub fn http(address: &str, port: u16) -> Service {
    Service { scheme: Scheme::Http, host: host(address), port: PortNumber::new(port).unwrap() }
}
