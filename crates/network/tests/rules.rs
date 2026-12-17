use std::net::Ipv4Addr;

use network::{
    Forward, HostNet, Iface, Path, PortNumber, Protocol, RuleState, Snapshot, VpsNet, host_chains, restore_input,
    vps_chains,
};

const VPS: &str = include_str!("fixtures/vps_nft.txt");

fn iface(name: &str) -> Iface {
    name.to_owned().try_into().unwrap()
}

fn port(number: u16) -> PortNumber {
    PortNumber::new(number).unwrap()
}

fn forward(id: i64, number: u16, protocol: Protocol, path: Path, target: [u8; 4]) -> Forward {
    let target = Ipv4Addr::from(target);
    Forward { id, port: port(number), protocol, path, target, target_port: port(number), enabled: true }
}

fn vps() -> VpsNet {
    VpsNet { public: iface("ens3"), wg: iface("wg0"), gateway: Some(Ipv4Addr::new(198, 51, 100, 2)) }
}

#[test]
fn direct_rule_goes_to_the_guest() {
    let chains = vps_chains(&[forward(15, 8010, Protocol::Udp, Path::Direct, [198, 51, 100, 5])], &vps());
    assert_eq!(
        chains.pre,
        [
            r#"-A PXH-PRE -i ens3 -p udp -m udp --dport 8010 -m comment --comment "pxh:15" -j DNAT --to-destination 198.51.100.5:8010"#
        ]
    );
    assert_eq!(
        chains.post,
        [
            r#"-A PXH-POST -d 198.51.100.5/32 -o wg0 -p udp -m udp --dport 8010 -m comment --comment "pxh:15" -j MASQUERADE"#
        ]
    );
    assert_eq!(
        chains.forward,
        [
            "-A PXH-FWD -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT",
            r#"-A PXH-FWD -d 198.51.100.5/32 -o wg0 -p udp -m udp --dport 8010 -m comment --comment "pxh:15" -j ACCEPT"#,
        ]
    );
}

#[test]
fn host_rule_takes_two_hops() {
    let mut rule = forward(24, 8080, Protocol::Tcp, Path::Host, [192, 0, 2, 41]);
    rule.target_port = port(80);
    let first = vps_chains(std::slice::from_ref(&rule), &vps());
    assert!(first.pre[0].ends_with("--to-destination 198.51.100.2:8080"), "a porta pública continua até o servidor");
    let second = host_chains(&[(rule, HostNet { wg: iface("wg1"), lan: iface("vmbr0") })]);
    assert_eq!(
        second.pre,
        [
            r#"-A PXH-PRE -i wg1 -p tcp -m tcp --dport 8080 -m comment --comment "pxh:24" -j DNAT --to-destination 192.0.2.41:80"#
        ]
    );
    assert_eq!(
        second.post,
        [
            r#"-A PXH-POST -d 192.0.2.41/32 -o vmbr0 -p tcp -m tcp --dport 80 -m comment --comment "pxh:24" -j MASQUERADE"#
        ]
    );
    assert_eq!(
        second.forward[1],
        r#"-A PXH-FWD -d 192.0.2.41/32 -i wg1 -o vmbr0 -p tcp -m tcp --dport 80 -m comment --comment "pxh:24" -j ACCEPT"#
    );
}

#[test]
fn both_protocols_and_disabled_rules() {
    let mut off = forward(2, 25, Protocol::Tcp, Path::Direct, [198, 51, 100, 5]);
    off.enabled = false;
    let direct = forward(1, 53, Protocol::Both, Path::Direct, [198, 51, 100, 5]);
    let chains = vps_chains(&[direct.clone(), off], &vps());
    assert_eq!((chains.pre.len(), chains.post.len(), chains.forward.len()), (2, 2, 3));
    assert!(host_chains(&[(direct, HostNet { wg: iface("wg0"), lan: iface("vmbr0") })]).pre.is_empty());
}

#[test]
fn host_path_without_gateway_creates_nothing() {
    let net = VpsNet { gateway: None, ..vps() };
    let chains = vps_chains(&[forward(1, 80, Protocol::Tcp, Path::Host, [192, 0, 2, 41])], &net);
    assert!(chains.pre.is_empty());
    assert_eq!(Snapshot::parse(VPS).state_of(&chains, 1, true), RuleState::Missing);
}

#[test]
fn restore_rebuilds_only_our_chains() {
    let chains = vps_chains(&[forward(15, 8010, Protocol::Udp, Path::Direct, [198, 51, 100, 5])], &vps());
    let text = restore_input(&chains);
    assert!(text.starts_with("*nat\n:PXH-PRE - [0:0]\n:PXH-POST - [0:0]\n") && text.ends_with("COMMIT\n"));
    assert_eq!(text.matches("COMMIT\n").count(), 2);
    assert!(text.contains("*filter\n:PXH-FWD - [0:0]\n"));
    let ours = |line: &str| line.starts_with("-A PXH-") || line.starts_with("-F PXH-");
    assert!(text.lines().filter(|l| l.starts_with('-')).all(ours), "{text}");
}

#[test]
fn state_is_read_from_the_machine() {
    let state = Snapshot::parse(VPS);
    let rules = [
        forward(15, 8010, Protocol::Udp, Path::Direct, [198, 51, 100, 5]),
        forward(24, 7777, Protocol::Tcp, Path::Host, [192, 0, 2, 41]),
        forward(30, 443, Protocol::Tcp, Path::Direct, [198, 51, 100, 5]),
    ];
    let expected = vps_chains(&rules, &vps());
    assert_eq!(state.state_of(&expected, 15, true), RuleState::Active);
    assert_eq!(state.state_of(&expected, 24, true), RuleState::Partial, "falta a linha em PXH-POST");
    assert_eq!(state.state_of(&expected, 30, true), RuleState::Missing);
    assert_eq!(state.state_of(&vps_chains(&[], &vps()), 99, false), RuleState::Disabled);
    assert_eq!(state.state_of(&vps_chains(&[], &vps()), 15, false), RuleState::Partial, "desativada, mas ainda lá");
    assert_eq!(state.unexpected(&vps_chains(&rules[..1], &vps())), [24]);
}

#[test]
fn rules_without_effect_are_not_active() {
    let expected = vps_chains(&[forward(15, 8010, Protocol::Udp, Path::Direct, [198, 51, 100, 5])], &vps());
    let check = |text: &str| Snapshot::parse(text).state_of(&expected, 15, true);
    for hook in ["-A PREROUTING -j PXH-PRE\n", "-A POSTROUTING -j PXH-POST\n", "-A FORWARD -j PXH-FWD\n"] {
        assert_eq!(check(&VPS.replace(hook, "")), RuleState::Missing, "{hook}");
    }
    let late = VPS
        .replace("-A PREROUTING -j PXH-PRE\n", "")
        .replace("-A POSTROUTING -j PXH-POST\n", "-A PREROUTING -j PXH-PRE\n-A POSTROUTING -j PXH-POST\n");
    assert_eq!(check(&late), RuleState::Missing, "uma regra antiga pega a porta antes");
    let blocked = VPS
        .replace("-A FORWARD -j PXH-FWD\n", "")
        .replace("icmp-host-prohibited\n", "icmp-host-prohibited\n-A FORWARD -j PXH-FWD\n");
    assert_eq!(check(&blocked), RuleState::Missing, "o bloqueio vem antes");
}

#[test]
fn foreign_rules_show_the_ports_they_take() {
    let state = Snapshot::parse(VPS);
    let covers = |number: u16, protocol| {
        state.foreign().iter().find(|r| r.covers(port(number), protocol)).map(|r| r.target.as_str())
    };
    assert_eq!(covers(1883, Protocol::Tcp), Some("198.51.100.3:1883"));
    assert_eq!(covers(1883, Protocol::Udp), None);
    assert_eq!(covers(8011, Protocol::Both), Some("198.51.100.3"), "lista de portas");
    assert_eq!(covers(8050, Protocol::Tcp), Some("198.51.100.9"), "faixa");
    assert_eq!(covers(9000, Protocol::Tcp), None, "as do Docker aparecem como programa em uso");
    assert_eq!(state.foreign().len(), 3, "nem as nossas nem as do WG Manager");
}

#[test]
fn unusual_foreign_rules_take_everything_they_may_match() {
    let text = "*nat\n-A PREROUTING -i ens3 -j DNAT --to-destination 198.51.100.7\n\
                -A PREROUTING -p tcp -m tcp ! --dport 22 -j DNAT --to-destination 198.51.100.8\nCOMMIT\n";
    let state = Snapshot::parse(text);
    assert!(state.foreign()[0].covers(port(5000), Protocol::Udp));
    assert!(
        state.foreign()[1].covers(port(5000), Protocol::Tcp) && !state.foreign()[1].covers(port(5000), Protocol::Udp)
    );
    assert!(Snapshot::parse("").foreign().is_empty());
}
