use protocol::tools::{V4, V6};
use tools::interfaces::{EditError, edit, edit_hosts, parse};

/// Como o instalador do Proxmox escreve, com uma linha feita à mão.
const FILE: &str = "\
# comentário do topo
auto lo
iface lo inet loopback

auto enp1s0
iface enp1s0 inet manual

auto vmbr0
iface vmbr0 inet static
        address 192.0.2.10/24
        gateway 192.0.2.1
        bridge-ports enp1s0
        bridge-stp off
        bridge-fd 0
        pre-up sleep 5
# depois

iface enp2s0 inet manual

source /etc/network/interfaces.d/*
";

fn fixed(address: &str, gateway: Option<&str>) -> V4 {
    V4::Static { address: address.parse().unwrap(), gateway: gateway.map(|g| g.parse().unwrap()) }
}

fn fixed6(address: &str, gateway: Option<&str>) -> V6 {
    V6::Static { address: address.parse().unwrap(), gateway: gateway.map(|g| g.parse().unwrap()) }
}

fn current() -> V4 {
    fixed("192.0.2.10/24", Some("192.0.2.1"))
}

#[test]
fn reads_what_is_declared() {
    let all = parse(FILE);
    let names: Vec<_> = all.iter().map(|d| (d.name.as_str(), d.kind, d.enabled)).collect();
    assert_eq!(names, [("enp1s0", "physical", true), ("vmbr0", "bridge", true), ("enp2s0", "physical", false)]);
    assert_eq!((&all[1].v4, &all[1].v6), (&Some(current()), &Some(V6::Off)));
    assert_eq!(all[1].ports, ["enp1s0"]);
}

#[test]
fn no_change_gives_the_same_file() {
    assert_eq!(edit(FILE, "vmbr0", true, &current(), &V6::Off).unwrap(), FILE);
}

#[test]
fn changes_only_the_address_lines() {
    let out = edit(FILE, "vmbr0", true, &fixed("198.51.100.7/25", Some("198.51.100.1")), &V6::Off).unwrap();
    let expected = FILE.replace(
        "        address 192.0.2.10/24\n        gateway 192.0.2.1\n",
        "\taddress 198.51.100.7/25\n\tgateway 198.51.100.1\n",
    );
    assert_eq!(out, expected);
}

#[test]
fn switches_to_dhcp_and_back() {
    let out = edit(FILE, "vmbr0", true, &V4::Dhcp, &V6::Off).unwrap();
    assert!(out.contains("iface vmbr0 inet dhcp\n        bridge-ports enp1s0\n"), "{out}");
    assert!(!out.contains("192.0.2.10"));
    let back = edit(&out, "vmbr0", true, &current(), &V6::Off).unwrap();
    assert_eq!(parse(&back), parse(FILE));
}

#[test]
fn ipv6_is_a_stanza_of_its_own() {
    let v6 = fixed6("2001:db8::10/64", Some("fe80::1"));
    let out = edit(FILE, "vmbr0", true, &current(), &v6).unwrap();
    assert!(
        out.contains(
            "        pre-up sleep 5\n\niface vmbr0 inet6 static\n\taddress 2001:db8::10/64\n\tgateway fe80::1\n# depois"
        ),
        "{out}"
    );
    assert_eq!(parse(&out)[1].v6, Some(v6));
    assert_eq!(parse(&out)[1].kind, "bridge");
    let auto = edit(&out, "vmbr0", true, &current(), &V6::Auto).unwrap();
    assert_eq!(parse(&auto)[1].v6, Some(V6::Auto));
    assert!(!auto.contains("2001:db8") && auto.contains("\taccept-ra 2\n"));
    let none = edit(&auto, "vmbr0", true, &current(), &V6::Off).unwrap();
    assert!(none.contains("iface vmbr0 inet6 manual\n\taccept-ra 0\n\tautoconf 0\n"), "{none}");
    let off = edit(&auto, "vmbr0", true, &V4::Off, &V6::Auto).unwrap();
    assert_eq!((&parse(&off)[1].v4, &parse(&off)[1].v6), (&Some(V4::Off), &Some(V6::Auto)));
}

#[test]
fn turns_interfaces_on_and_off() {
    let out = edit(FILE, "enp2s0", true, &V4::Dhcp, &V6::Off).unwrap();
    assert!(out.contains("auto enp2s0\niface enp2s0 inet dhcp\n"), "{out}");
    let off = edit(&out, "enp2s0", false, &V4::Dhcp, &V6::Off).unwrap();
    assert!(!off.contains("auto enp2s0") && off.contains("iface enp2s0 inet dhcp"));
    let shared = "auto lo eth0 eth1\niface eth0 inet manual\niface eth1 inet manual\n";
    let out = edit(shared, "eth0", false, &V4::Off, &V6::Off).unwrap();
    assert_eq!(out, "auto lo eth1\niface eth0 inet manual\niface eth1 inet manual\n");
}

#[test]
fn refuses_addresses_that_cannot_work() {
    let try4 = |v4: V4| edit(FILE, "vmbr0", true, &v4, &V6::Off).unwrap_err();
    for bad in ["192.0.2.0/24", "192.0.2.255/24", "127.0.0.5/8", "224.0.0.1/24", "0.0.0.0/0"] {
        assert_eq!(try4(fixed(bad, None)), EditError::Address, "{bad}");
    }
    assert_eq!(try4(fixed("192.0.2.10/24", Some("198.51.100.1"))), EditError::Gateway);
    assert_eq!(try4(fixed("192.0.2.10/24", Some("192.0.2.10"))), EditError::Gateway);
    let second = edit(FILE, "enp2s0", true, &fixed("198.51.100.2/24", Some("198.51.100.1")), &V6::Off);
    assert_eq!(second, Err(EditError::GatewayTaken), "dois gateways deixam a saída ao acaso");
    let v6 = |v6: V6| edit(FILE, "vmbr0", true, &current(), &v6).unwrap_err();
    assert_eq!(v6(fixed6("::1/128", None)), EditError::Address);
    assert_eq!(v6(fixed6("2001:db8::1/64", Some("2001:db8:1::1"))), EditError::Gateway);
}

#[test]
fn a_bridge_port_has_no_settings_of_its_own() {
    assert_eq!(edit(FILE, "enp1s0", false, &V4::Off, &V6::Off), Err(EditError::Port));
}

#[test]
fn leaves_alone_what_it_does_not_understand() {
    let old = "iface eth0 inet static\n  address 192.0.2.5\n  netmask 255.255.255.0\n";
    assert_eq!(parse(old)[0].v4, Some(fixed("192.0.2.5/24", None)), "formato antigo");
    for odd in [
        "iface eth0 inet static\n  address 192.0.2.5/24\n  address 192.0.2.6/24\n",
        "iface eth0 inet ppp\n",
        "iface eth0 inet static\n  address 192.0.2.5/24\niface eth0 inet static\n  address 192.0.2.6/24\n",
        "iface eth0\n  address 192.0.2.5/24\n",
    ] {
        assert_eq!(parse(odd)[0].v4, None, "{odd}");
        assert_eq!(edit(odd, "eth0", true, &V4::Dhcp, &V6::Off), Err(EditError::Unsupported));
    }
    assert_eq!(edit(FILE, "lo", true, &V4::Dhcp, &V6::Off), Err(EditError::Unsupported));
    assert_eq!(edit(FILE, "wg0", true, &V4::Dhcp, &V6::Off), Err(EditError::Unsupported));
}

#[test]
fn hosts_follows_the_new_address() {
    let hosts = "127.0.0.1 localhost\n192.0.2.10 pve.example pve\n192.0.2.100 outro\n";
    let out = edit_hosts(hosts, "192.0.2.10".parse().unwrap(), "198.51.100.7".parse().unwrap());
    assert_eq!(out, "127.0.0.1 localhost\n198.51.100.7 pve.example pve\n192.0.2.100 outro\n");
}
