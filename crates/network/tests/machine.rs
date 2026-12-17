use network::machine::{Route, addresses, default_route, listeners};
use network::{Owner, PortNumber, Proto, Protocol, RuleState, Snapshot, apply_input, hooks_input};

const VPS: &str = include_str!("fixtures/vps_nft.txt");
const SS: &str = r#"tcp   LISTEN 0      511          0.0.0.0:80        0.0.0.0:*    users:(("nginx",pid=1,fd=6),("nginx",pid=2,fd=6))
tcp   LISTEN 0      128        127.0.0.1:631       0.0.0.0:*    users:(("cupsd",pid=3,fd=7))
tcp   LISTEN 0      128             [::]:22           [::]:*    users:(("sshd",pid=4,fd=4))
tcp   LISTEN 0      128            [::1]:6010         [::]:*    users:(("sshd",pid=5,fd=4))
udp   UNCONN 0      0    127.0.0.53%lo:53         0.0.0.0:*    users:(("systemd-resolve",pid=6,fd=1))
udp   UNCONN 0      0            0.0.0.0:51820      0.0.0.0:*
"#;

#[test]
fn listeners_reachable_from_outside() {
    let found: Vec<_> = listeners(SS).into_iter().map(|l| (l.protocol, l.port, l.program)).collect();
    assert_eq!(
        found,
        [(Proto::Tcp, 80, Some("nginx".into())), (Proto::Tcp, 22, Some("sshd".into())), (Proto::Udp, 51820, None)]
    );
}

#[test]
fn addresses_and_default_route() {
    let text = "1: lo    inet 127.0.0.1/8 scope host lo\\       valid_lft forever\n5: vmbr0    inet 192.0.2.10/24 brd 192.0.2.255 scope global vmbr0\\       valid_lft forever\n7: wg0    inet 198.51.100.2/24 scope global wg0\\ valid_lft forever\n";
    let found = addresses(text);
    assert_eq!((found.len(), found[1].0.as_str(), found[1].1.to_string()), (3, "vmbr0", "192.0.2.10/24".into()));
    let route = default_route("default via 192.0.2.1 dev vmbr0 proto kernel onlink\n").unwrap();
    assert_eq!(route, Route { via: Some("192.0.2.1".parse().unwrap()), iface: "vmbr0".to_owned().try_into().unwrap() });
    assert_eq!(default_route("default dev ppp0 scope link\n").unwrap().via, None);
    assert!(default_route("").is_none());
}

/// Aplica a entrada gerada como o `iptables-restore --noflush` faria, só com os ganchos.
fn apply(save: &str, input: &str) -> String {
    let (mut lines, mut table): (Vec<String>, &str) = (save.lines().map(Into::into).collect(), "");
    for line in input.lines() {
        if let Some(name) = line.strip_prefix('*') {
            table = name;
        } else if let Some(rule) = line.strip_prefix("-D ") {
            let at = lines.iter().position(|l| *l == format!("-A {rule}")).expect("remover algo que não existe falha");
            lines.remove(at);
        } else if let Some(rest) = line.strip_prefix("-I ") {
            let (chain, rule) = rest.split_once(" 1 ").unwrap();
            let start = lines.iter().position(|l| *l == format!("*{table}")).unwrap();
            let prefix = format!("-A {chain} ");
            let end = start + lines[start..].iter().position(|l| l == "COMMIT").unwrap();
            let at = (start..end).find(|i| lines[*i].starts_with(&prefix)).unwrap_or(end);
            lines.insert(at, format!("-A {chain} {rule}"));
        }
    }
    lines.join("\n")
}

fn legacy_machine() -> String {
    let chains = |text: &str| text.replace("PXH-", "WGM-").replace("pxh:", "wgm:");
    let ours: String = VPS.lines().filter(|l| !l.contains("WGM-")).map(|l| chains(l) + "\n").collect();
    ours
}

#[test]
fn hooks_are_swapped_and_restored() {
    let before = legacy_machine();
    let legacy = Snapshot::parse(&before);
    assert_eq!((legacy.owner(), Snapshot::parse(VPS).owner()), (Some(Owner::Legacy), Some(Owner::ProxHaven)));

    let swap = hooks_input(&legacy, Some(Owner::ProxHaven));
    assert_eq!(swap.matches("COMMIT").count(), 2, "uma operação por tabela");
    assert!(swap.starts_with("*filter"), "a liberação vem antes do encaminhamento");
    let after = apply(&before, &swap);
    assert_eq!(Snapshot::parse(&after).owner(), Some(Owner::ProxHaven));
    assert!(!after.contains("-j WGM-"));

    let back = apply(&after, &hooks_input(&Snapshot::parse(&after), Some(Owner::Legacy)));
    assert_eq!(Snapshot::parse(&back).owner(), Some(Owner::Legacy));
    assert!(!back.contains("-j PXH-"));
    assert_eq!(legacy.foreign(), Snapshot::parse(&back).foreign(), "as demais regras não mudam");
}

#[test]
fn hooks_survive_repeated_and_missing_rules() {
    let twice = VPS.replace("-A PREROUTING -j PXH-PRE\n", "-A PREROUTING -j PXH-PRE\n-A PREROUTING -j PXH-PRE\n");
    let fixed = apply(&twice, &hooks_input(&Snapshot::parse(&twice), Some(Owner::ProxHaven)));
    assert_eq!(fixed.matches("-A PREROUTING -j PXH-PRE").count(), 1);
    let none = apply(VPS, &hooks_input(&Snapshot::parse(VPS), None));
    assert!(Snapshot::parse(&none).owner().is_none() && !none.contains("-j PXH-"));
    assert_eq!(apply(&none, &hooks_input(&Snapshot::parse(&none), None)), none);
}

#[test]
fn the_old_panel_rules_are_read_the_same_way() {
    let legacy = legacy_machine();
    let same = Snapshot::parse(VPS);
    let read = Snapshot::parse_as(&legacy, Owner::Legacy);
    let empty = network::vps_chains(
        &[],
        &network::VpsNet {
            public: "ens3".to_owned().try_into().unwrap(),
            wg: "wg0".to_owned().try_into().unwrap(),
            gateway: None,
        },
    );
    assert_eq!((read.unexpected(&empty), read.hooked()), (same.unexpected(&empty), true));
    assert_eq!(Snapshot::parse(&legacy).state_of(&empty, 15, false), RuleState::Disabled);
    assert!(read.foreign()[0].covers(PortNumber::new(1883).unwrap(), Protocol::Tcp));
}

#[test]
fn applying_rebuilds_our_chains_and_takes_the_hooks() {
    let before = legacy_machine();
    let chains = network::vps_chains(
        &[],
        &network::VpsNet {
            public: "ens3".to_owned().try_into().unwrap(),
            wg: "wg0".to_owned().try_into().unwrap(),
            gateway: None,
        },
    );
    let text = apply_input(&chains, &Snapshot::parse(&before), Some(Owner::ProxHaven));
    assert!(text.starts_with("*filter\n:PXH-FWD - [0:0]\n-F PXH-FWD\n-A PXH-FWD -m conntrack"), "{text}");
    assert_eq!(text.matches("COMMIT").count(), 2);
    let after = apply(&before, &text);
    assert_eq!(Snapshot::parse(&after).owner(), Some(Owner::ProxHaven));
}
