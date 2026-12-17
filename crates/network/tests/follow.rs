use std::net::Ipv4Addr;

use network::follow::{Decision, FollowIssue, GuestNet, Lan, Sighting, decide, parse_neighbors, sightings};

const LXC: &str = "arch: amd64
hostname: jogos
net0: name=eth0,bridge=vmbr0,firewall=1,hwaddr=BC:24:11:00:00:01,ip=dhcp,type=veth
net1: name=eth1,bridge=vmbr1,hwaddr=BC:24:11:00:00:02,ip=192.0.2.60/24,type=veth

[antes-da-mudanca]
hostname: antigo
net0: name=eth0,bridge=vmbr0,hwaddr=BC:24:11:00:00:09,ip=192.0.2.9/24,type=veth
";
const QEMU: &str = "name: windows\nscsi0: local:vm-201,size=32G\nnet0: virtio=BC:24:11:00:00:03,bridge=vmbr0,firewall=1\nipconfig0: ip=192.0.2.77/24\n";
const NEIGH: &str = "192.0.2.41 dev vmbr0 lladdr bc:24:11:00:00:01 REACHABLE
192.0.2.40 dev vmbr0 lladdr bc:24:11:00:00:01 STALE
192.0.2.50 dev vmbr0 lladdr bc:24:11:00:00:03 ref 1 used 0/0/0 probes 1 DELAY
192.0.2.51 dev vmbr0 FAILED
192.0.2.52 dev vmbr0 lladdr 00:00:5e:00:53:01 REACHABLE
fe80::1 dev vmbr0 lladdr bc:24:11:00:00:01 router REACHABLE
";

fn ip(last: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, last)
}

fn lan() -> Lan {
    Lan { server: "192.0.2.10/24".parse().unwrap(), router: Some(ip(1)) }
}

fn seen(vmid: Option<u32>, last: u8, fresh: bool) -> Sighting {
    Sighting { vmid, ip: ip(last), fresh }
}

#[test]
fn guest_files_are_read_without_snapshots() {
    let lxc = GuestNet::parse(109, LXC);
    assert_eq!((lxc.name.as_deref(), lxc.macs.len(), lxc.fixed.as_slice()), (Some("jogos"), 2, &[ip(60)][..]));
    let vm = GuestNet::parse(101, QEMU);
    assert_eq!((vm.name.as_deref(), vm.macs.len()), (Some("windows"), 1));
    assert!(vm.fixed.is_empty(), "o endereço do cloud-init pode não estar em uso");
}

#[test]
fn neighbors_are_matched_by_mac() {
    let guests = [GuestNet::parse(109, LXC), GuestNet::parse(101, QEMU)];
    let seen_now = sightings(&guests, &parse_neighbors(NEIGH));
    assert_eq!(seen_now.len(), 5);
    for expected in [
        seen(Some(109), 60, true),
        seen(Some(109), 41, true),
        seen(Some(109), 40, false),
        seen(Some(101), 50, true),
        seen(None, 52, true),
    ] {
        assert!(seen_now.contains(&expected), "{expected:?}");
    }
}

#[test]
fn a_new_address_needs_two_readings() {
    let moved = [seen(Some(109), 41, true), seen(Some(109), 40, false)];
    assert_eq!(decide(ip(40), 109, &moved, None, &lan()), Decision::Wait(ip(41)));
    assert_eq!(decide(ip(40), 109, &moved, Some(ip(41)), &lan()), Decision::Move(ip(41)));
    assert_eq!(decide(ip(40), 109, &moved, Some(ip(42)), &lan()), Decision::Wait(ip(41)));
}

#[test]
fn nothing_changes_without_fresh_evidence() {
    assert_eq!(decide(ip(40), 109, &[], None, &lan()), Decision::Keep, "desligada");
    assert_eq!(decide(ip(40), 109, &[seen(Some(109), 40, true)], None, &lan()), Decision::Keep);
    assert_eq!(decide(ip(40), 109, &[seen(Some(109), 41, false)], Some(ip(41)), &lan()), Decision::Keep);
    let both = [seen(Some(109), 40, true), seen(Some(109), 41, true)];
    assert_eq!(decide(ip(40), 109, &both, Some(ip(41)), &lan()), Decision::Keep, "o atual continua valendo");
}

#[test]
fn addresses_that_cannot_be_the_guest_are_refused() {
    for last in [1, 10] {
        let seen_now = [seen(Some(109), last, true)];
        assert_eq!(decide(ip(40), 109, &seen_now, Some(ip(last)), &lan()), Decision::Warn(FollowIssue::OutsideLan));
    }
    let outside = Sighting { ip: Ipv4Addr::new(198, 51, 100, 7), ..seen(Some(109), 0, true) };
    assert_eq!(decide(ip(40), 109, &[outside], None, &lan()), Decision::Warn(FollowIssue::OutsideLan));
}

#[test]
fn an_address_used_by_someone_else_is_reported() {
    let taken = |vmid| Decision::Warn(FollowIssue::AddressTaken { vmid });
    assert_eq!(decide(ip(40), 109, &[seen(Some(101), 40, true)], None, &lan()), taken(Some(101)));
    assert_eq!(decide(ip(40), 109, &[seen(None, 40, true)], None, &lan()), taken(None));
    assert_eq!(decide(ip(40), 109, &[seen(None, 40, false)], None, &lan()), Decision::Keep, "leitura antiga");
    let both = [seen(Some(109), 41, true), seen(Some(101), 41, true)];
    assert_eq!(decide(ip(40), 109, &both, Some(ip(41)), &lan()), taken(Some(101)), "dois com o mesmo endereço");
    let swapped = [seen(Some(109), 41, true), seen(Some(101), 40, true)];
    assert_eq!(decide(ip(40), 109, &swapped, Some(ip(41)), &lan()), Decision::Move(ip(41)), "trocaram de endereço");
}
