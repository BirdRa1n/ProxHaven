//! Scripts de `helper::run` contra iptables, WireGuard e systemd de verdade.
//!
//! Ignorados sem `PROXHAVEN_LAB=1` no Linux, com root. No CI: job `lab` em `.github/workflows/ci.yml`.
//!
//! Rodam um de cada vez (`--test-threads=1`): a unidade `proxhaven-rollback` do systemd é uma só para
//! todas as redes simuladas, e a volta de um teste pararia a volta agendada de outro.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use helper::run::{Script, disarmed, persisted};
use lab::{HOST_WG, LAN_GUEST, Lab, Proto, VPS_PUBLIC, VPS_WG, WGP_WG, forward, iface};
use network::wg::{PrivateKey, parse_dump};
use network::{Chains, HostNet, Owner, Path, VpsNet, host_chains, vps_chains};
use pve_client::Secret;

/// Porta pública 8080 → máquina com WireGuard (direto); 8081 → máquina na rede local (pelo servidor).
fn vps_rules() -> Chains {
    let rules = [forward(1, 8080, Path::Direct, WGP_WG, 9000), forward(2, 8081, Path::Host, LAN_GUEST, 9001)];
    vps_chains(&rules, &VpsNet { public: iface("pub0"), wg: iface("wg0"), gateway: Some(HOST_WG) })
}

fn host_rules() -> Chains {
    let rule = forward(2, 8081, Path::Host, LAN_GUEST, 9001);
    host_chains(&[(rule, HostNet { wg: iface("wg0"), lan: iface("lan0") })])
}

fn owner(lab: &Lab) -> Option<Owner> {
    lab.snapshot("vps").owner()
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn forwards_tcp_and_udp_on_both_paths() {
    let lab = Lab::new("fwd");
    let _direct = lab.serve("wgp", 9000, "direto");
    let _lan = lab.serve("lan", 9001, "rede-local");
    assert_eq!(lab.ask("inet", Proto::Tcp, VPS_PUBLIC, 8080), None, "nada passa antes das regras");

    lab.apply("vps", &vps_rules()).await;
    lab.apply("host", &host_rules()).await;
    for proto in [Proto::Tcp, Proto::Udp] {
        assert_eq!(lab.ask_until("inet", proto, VPS_PUBLIC, 8080), "direto", "{proto:?}");
        assert_eq!(lab.ask_until("inet", proto, VPS_PUBLIC, 8081), "rede-local", "{proto:?}");
    }
    assert_eq!(owner(&lab), Some(Owner::ProxHaven));
    assert!(lab.snapshot("host").hooked());
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn hook_swap_never_drops_traffic_and_rollback_restores_wgm() {
    let lab = Lab::new("swap");
    let _direct = lab.serve("wgp", 9000, "direto");
    lab.install_legacy("vps", &vps_rules()).await;
    assert_eq!(owner(&lab), Some(Owner::Legacy));
    assert_eq!(lab.ask_until("inet", Proto::Tcp, VPS_PUBLIC, 8080), "direto");

    // Conexões novas o tempo todo: um instante sem ganchos as recusaria.
    let probe = lab.probe("inet", VPS_PUBLIC, 8080, 8);
    tokio::time::sleep(Duration::from_millis(500)).await;
    for _ in 0..5 {
        lab.apply("vps", &vps_rules()).await;
        assert_eq!(owner(&lab), Some(Owner::ProxHaven));
        assert!(lab.snapshot("vps").has_legacy(), "as cadeias WGM ficam guardadas");
        tokio::time::sleep(Duration::from_millis(200)).await;

        lab.run("vps", Script::Rollback).await.expect("Rollback");
        assert_eq!(owner(&lab), Some(Owner::Legacy));
        assert!(lab.sh("vps", "iptables-save").contains(":PXH-PRE"), "as cadeias PXH continuam lá");
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let result = probe.finish();
    let counts: Vec<u32> = result.split_whitespace().map(|n| n.parse().expect("número")).collect();
    assert_eq!(counts[1], 0, "conexões recusadas durante a troca: {result}");
    assert!(counts[0] > 100, "poucas conexões para valer o teste: {result}");
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn arm_rolls_back_by_itself_and_disarm_cancels() {
    let lab = Lab::new("arm");
    if lab.try_sh("vps", "command -v systemd-run && systemctl show -p Version --value").is_err() {
        eprintln!("sem systemd nesta máquina: volta automática não testada");
        return;
    }
    lab.install_legacy("vps", &vps_rules()).await;
    lab.apply("vps", &vps_rules()).await;
    assert_eq!(owner(&lab), Some(Owner::ProxHaven));

    lab.run("vps", Script::Arm { seconds: 2 }).await.expect("Arm");
    let planned = lab
        .try_sh("vps", "systemctl show -p ExecStart proxhaven-rollback.service; cat /run/proxhaven-helper/rollback.sh");
    let start = std::time::Instant::now();
    while owner(&lab) != Some(Owner::Legacy) {
        if start.elapsed() > Duration::from_secs(20) {
            let seen = lab.try_sh(
                "vps",
                "systemctl status --no-pager proxhaven-rollback.timer proxhaven-rollback.service; \
                 journalctl --no-pager -n 40 -u proxhaven-rollback.service -u proxhaven-rollback.timer; iptables-save",
            );
            panic!("a volta automática não aconteceu\nagendado: {planned:?}\nvisto: {seen:?}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let disarm = lab.run("vps", Script::Disarm).await.expect("Disarm");
    assert!(!disarmed(&disarm), "a volta já aconteceu");

    lab.apply("vps", &vps_rules()).await;
    lab.run("vps", Script::Arm { seconds: 60 }).await.expect("Arm");
    let disarm = lab.run("vps", Script::Disarm).await.expect("Disarm");
    assert!(disarmed(&disarm), "{disarm:?}");
    assert!(lab.try_sh("vps", "systemctl is-active --quiet proxhaven-rollback.service").is_err());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(owner(&lab), Some(Owner::ProxHaven), "cancelada, a volta não acontece");
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn write_wireguard_keeps_the_tunnel_up() {
    let lab = Lab::new("wg");
    let ifindex = || lab.sh("host", "cat /sys/class/net/wg0/ifindex");
    let before = ifindex();
    let ping = lab.probe_ping("host", VPS_WG, 60);
    tokio::time::sleep(Duration::from_millis(500)).await;

    let extra = PrivateKey::random().public();
    let text = format!("{}\n[Peer]\nPublicKey = {extra}\nAllowedIPs = 10.10.0.9/32\n", lab.host_conf());
    let script = Script::WriteWireguard { iface: iface("wg0"), text: Secret::new(text) };
    lab.run("host", script).await.expect("WriteWireguard");

    let received = ping.finish();
    assert!(received.trim().parse::<u32>().expect("contagem do ping") >= 58, "pacotes perdidos: {received}");
    assert_eq!(ifindex(), before, "a interface não foi recriada");
    let peers = lab.sh("host", "wg show wg0 latest-handshakes");
    assert!(peers.contains(extra.as_str()), "{peers}");
    let vps = peers.lines().find(|line| line.starts_with(lab.vps_key.public().as_str())).expect("participante");
    assert_ne!(vps.split_whitespace().nth(1), Some("0"), "o contato com a VPS continua: {peers}");
    let kept = std::fs::read_dir(lab.etc("host").join("wireguard")).expect("pasta").count();
    assert_eq!(kept, 2, "a configuração anterior fica guardada");
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn persist_writes_the_rules_file() {
    let lab = Lab::new("save");
    lab.apply("vps", &vps_rules()).await;
    let output = lab.run("vps", Script::Persist).await.expect("Persist");
    assert!(persisted(&output), "{output:?}");
    let path = lab.etc("vps").join("iptables/rules.v4");
    let saved = std::fs::read_to_string(&path).expect("rules.v4");
    assert!(saved.contains("-A PREROUTING -j PXH-PRE") && saved.contains("pxh:1"), "{saved}");
    let mode = std::fs::metadata(&path).expect("rules.v4").permissions().mode() & 0o777;
    assert_eq!(mode, 0o640);
}

#[tokio::test]
#[cfg_attr(not(lab), ignore = "exige Linux, root e PROXHAVEN_LAB=1")]
async fn read_state_parses_a_real_machine() {
    let lab = Lab::new("read");
    let _listener = lab.serve("vps", 7000, "x");
    lab.apply("vps", &vps_rules()).await;
    lab.wait("servidor ouvindo", || lab.sh("vps", "ss -Htln").contains(":7000"));

    let state = lab.state("vps").await;
    assert!(state.forwarding);
    assert!(state.addresses.contains("198.51.100.1/24") && state.addresses.contains("10.10.0.1/24"));
    assert!(state.sockets.contains(":7000"), "{}", state.sockets);
    assert!(state.rules.as_deref().is_some_and(|rules| rules.contains("-A PXH-PRE")));
    let dump = state.wireguard.expect("wg show");
    assert!(!dump.contains(lab.vps_key.expose().as_str()), "a chave privada fica na máquina");
    let interfaces = parse_dump(&dump);
    assert_eq!(interfaces.len(), 1);
    assert_eq!((interfaces[0].name.as_str(), interfaces[0].port), ("wg0", 51820));
    assert_eq!(interfaces[0].peers.len(), 2);
    assert!(interfaces[0].peers.iter().all(|peer| peer.last_seen.is_some()), "{dump}");
}
