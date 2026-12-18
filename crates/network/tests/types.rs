use network::{Hostname, Iface, Name, PortNumber, Protocol, User, WgKey};
use serde::de::DeserializeOwned;

const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// Vale para a conversão e para o JSON, que é por onde os pedidos chegam.
fn check<T: TryFrom<String> + DeserializeOwned>(text: &str) -> bool {
    let json = serde_json::to_string(text).unwrap();
    let (direct, parsed) = (T::try_from(text.to_owned()).is_ok(), serde_json::from_str::<T>(&json).is_ok());
    assert_eq!(direct, parsed, "{text:?}");
    direct
}

#[test]
fn dangerous_text_is_refused() {
    for text in ["", "-o x", "-x", "a\nb", "a;b", "$(x)", "`x`", "a b", "a'b", "a\"b", "a/b", "a\0b", "é"] {
        assert!(!check::<Iface>(text), "interface {text:?}");
        assert!(!check::<Hostname>(text), "endereço {text:?}");
        assert!(!check::<User>(text), "usuário {text:?}");
        assert!(!check::<WgKey>(text), "chave {text:?}");
    }
    for text in ["", "  ", "a\nb", "a\u{1b}[0m"] {
        assert!(!check::<Name>(text), "nome {text:?}");
    }
}

#[test]
fn usual_values_are_accepted() {
    assert!(check::<Iface>("enp0s6") && check::<Iface>("wg0") && check::<Iface>("vmbr0.10"));
    assert!(check::<Hostname>("vps.example.com") && check::<Hostname>("203.0.113.5"));
    assert!(check::<User>("ubuntu") && check::<User>("root"));
    assert!(check::<Name>("Servidor de jogos #1 (São Paulo)"));
    assert!(check::<WgKey>(KEY));
}

#[test]
fn limits_are_enforced() {
    assert!(check::<Iface>(&"a".repeat(15)) && !check::<Iface>(&"a".repeat(16)));
    assert!(check::<Name>(&"ã".repeat(60)) && !check::<Name>(&"ã".repeat(61)));
    assert!(!check::<Hostname>(&format!("{}.example.com", "a".repeat(64))));
    assert!(!check::<Hostname>(&format!("{}com", "abc.".repeat(80))));
    assert!(!check::<Hostname>("a..b") && !check::<Hostname>("a-.b") && !check::<Hostname>("999.1.1.1"));
    assert!(!check::<WgKey>(&KEY[..40]) && !check::<WgKey>(&KEY.replace('=', "A")));
    assert!(!check::<Iface>(".") && !check::<Iface>(".."));
}

#[test]
fn port_zero_does_not_exist() {
    assert!(serde_json::from_str::<PortNumber>("0").is_err() && serde_json::from_str::<PortNumber>("65536").is_err());
    assert_eq!(serde_json::from_str::<PortNumber>("443").unwrap().get(), 443);
}

#[test]
fn both_means_tcp_and_udp() {
    assert_eq!(Protocol::Both.each().len(), 2);
    assert!(Protocol::Both.overlaps(Protocol::Udp) && !Protocol::Tcp.overlaps(Protocol::Udp));
}
