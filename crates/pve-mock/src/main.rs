//! Inicia o simulador em uma porta fixa e grava o certificado, para os testes de ponta a ponta.

use std::net::SocketAddr;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let usage = "uso: pve-mock <endereço:porta> <arquivo-do-certificado.pem>";
    let addr: SocketAddr = args.next().and_then(|a| a.parse().ok()).expect(usage);
    let cert = args.next().expect(usage);
    let mock = pve_mock::MockPve::start_on(addr).await;
    std::fs::write(cert, pve_mock::pem(&mock.leaf_der())).expect("gravar certificado");
    println!("{}", mock.url());
    std::future::pending::<()>().await;
}
