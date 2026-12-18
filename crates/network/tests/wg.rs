use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use ipnet::Ipv4Net;
use network::WgKey;
use network::wg::{PeerConf, PrivateKey, add_peer, free_address, free_subnet, parse_dump, remove_peer};

fn net(text: &str) -> Ipv4Net {
    text.parse().unwrap()
}

fn key(byte: u8) -> WgKey {
    BASE64_STANDARD.encode([byte; 32]).try_into().unwrap()
}

/// Chave em hexadecimal, como na RFC, para base64.
fn hex(text: &str) -> String {
    let bytes = (0..32).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap());
    BASE64_STANDARD.encode(bytes.collect::<Vec<_>>())
}

#[test]
fn public_key_matches_a_known_pair() {
    // Par "Bob" da RFC 7748, seção 6.1.
    let private = hex("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let expected = hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f");
    let private = PrivateKey::parse(&private).unwrap();
    assert_eq!(private.public().as_str(), expected);
    assert_eq!(format!("{private:?}"), "***");
    assert_ne!(PrivateKey::random().public(), PrivateKey::random().public());
}

#[test]
fn free_address_skips_peers_in_use() {
    let server = net("198.51.100.1/24");
    let used = [net("198.51.100.2/32"), net("198.51.100.3/32"), net("0.0.0.0/0")];
    assert_eq!(free_address(&used, server), Some(net("198.51.100.4/24")));
    assert_eq!(free_address(&[net("198.51.100.0/25")], server), Some(net("198.51.100.128/24")));
    assert_eq!(free_address(&[net("198.51.100.2/32")], net("198.51.100.1/30")), None);
}

#[test]
fn free_subnet_avoids_known_networks() {
    assert_eq!(free_subnet(&[]), Some(net("10.10.0.0/24")));
    assert_eq!(free_subnet(&[net("10.10.0.0/16"), net("0.0.0.0/0")]), Some(net("10.20.0.0/24")));
    assert_eq!(free_subnet(&[net("10.0.0.0/8")]), None);
}

const CONF: &str = "[Interface]
Address = 198.51.100.1/24
PostUp = iptables -t nat -A POSTROUTING -o ens3 -j MASQUERADE
ListenPort = 51820

[Peer]
# Servidor
PublicKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=
AllowedIPs = 198.51.100.2/32

# Celular
[Peer]
PublicKey=AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=
AllowedIPs = 198.51.100.3/32
";

#[test]
fn editing_peers_keeps_the_rest_of_the_file() {
    let removed = remove_peer(CONF, &key(1));
    assert!(!removed.contains("AQEBAQ") && !removed.contains("# Servidor"));
    assert!(removed.contains("PostUp = iptables") && removed.contains("# Celular\n[Peer]\nPublicKey=AgIC"));
    assert!(!remove_peer(CONF, &key(2)).contains("# Celular"));
    assert_eq!(remove_peer(CONF, &key(9)), CONF);

    let peer = PeerConf {
        key: key(3),
        name: Some("Jogos".to_owned().try_into().unwrap()),
        address: "198.51.100.4".parse().unwrap(),
    };
    let added = add_peer(CONF, &peer);
    assert!(added.starts_with(CONF), "o que existia não muda");
    assert!(added.ends_with(&format!("\n[Peer]\n# Jogos\nPublicKey = {}\nAllowedIPs = 198.51.100.4/32\n", key(3))));
    assert_eq!(add_peer(&added, &peer).matches("[Peer]").count(), 3, "repetir não duplica");
    assert_eq!(remove_peer(&added, &key(3)).trim_end(), CONF.trim_end());
}

#[test]
fn dump_lists_interfaces_and_peers() {
    let text = format!(
        "wg0\t-\t{}\t51820\toff\nwg0\t{}\t-\t203.0.113.7:4500\t198.51.100.2/32,198.51.100.64/26\t1797538773\t10\t20\t25\nwg0\t{}\t-\t(none)\t(none)\t0\t0\t0\toff\nlixo\n",
        key(1),
        key(2),
        key(3)
    );
    let interfaces = parse_dump(&text);
    assert_eq!((interfaces.len(), interfaces[0].name.as_str(), interfaces[0].port), (1, "wg0", 51820));
    let peers = &interfaces[0].peers;
    assert_eq!((peers[0].allowed.len(), peers[0].last_seen, peers[0].rx, peers[0].tx), (2, Some(1797538773), 10, 20));
    assert_eq!((peers[1].endpoint.as_deref(), peers[1].last_seen, peers[1].allowed.len()), (None, None, 0));
}
