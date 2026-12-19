//! Leitura e edição de `/etc/network/interfaces`.
//!
//! A edição mexe só nas linhas de endereço da interface escolhida. Comentários, opções de ponte e
//! tudo o que o painel não conhece continuam como estavam.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use ipnet::{IpNet, Ipv4Net, Ipv6Net};
use protocol::tools::{V4, V6};

/// Opções que definem o endereço, e que a edição substitui.
const ADDRESS_KEYS: [&str; 7] = ["address", "netmask", "gateway", "broadcast", "network", "accept-ra", "autoconf"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    pub name: String,
    pub kind: &'static str,
    pub ports: Vec<String>,
    pub enabled: bool,
    /// `None`: configuração que o painel não edita.
    pub v4: Option<V4>,
    pub v6: Option<V6>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    /// Não está no arquivo, ou usa algo que o painel não edita.
    Unsupported,
    /// Endereço de rede, de difusão, de loopback ou multicast.
    Address,
    /// O gateway não está na mesma rede do endereço.
    Gateway,
    /// Outra interface já tem gateway.
    GatewayTaken,
    /// Faz parte de uma ponte ou agregação, que é quem tem o endereço.
    Port,
    /// Há máquinas ligadas nesta ponte.
    InUse,
}

impl EditError {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::Address => "address",
            Self::Gateway => "gateway",
            Self::GatewayTaken => "gateway_taken",
            Self::Port => "port",
            Self::InUse => "in_use",
        }
    }
}

pub fn revision(text: &str) -> String {
    let mut hash = DefaultHasher::new();
    text.hash(&mut hash);
    format!("{:016x}", hash.finish())
}

fn words(line: &str) -> Vec<&str> {
    let line = line.trim_start();
    if line.starts_with('#') { Vec::new() } else { line.split_whitespace().collect() }
}

fn starts_stanza(words: &[&str]) -> bool {
    words.first().is_some_and(|w| {
        matches!(*w, "auto" | "iface" | "mapping" | "source" | "source-directory" | "rename" | "template" | "vlan")
            || w.starts_with("allow-")
            || w.starts_with("no-")
    })
}

/// Trecho `iface`, em linhas: a primeira é a própria declaração.
struct Stanza<'a> {
    from: usize,
    to: usize,
    name: &'a str,
    family: &'a str,
    method: &'a str,
    options: Vec<Vec<&'a str>>,
}

fn stanzas(text: &str) -> Vec<Stanza<'_>> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<Stanza<'_>> = Vec::new();
    let mut open = false;
    for (at, line) in lines.iter().enumerate() {
        let words = words(line);
        if starts_stanza(&words) {
            open = words[0] == "iface" && words.len() >= 2;
            if open {
                let (family, method) =
                    (words.get(2).copied().unwrap_or_default(), words.get(3).copied().unwrap_or_default());
                out.push(Stanza { from: at, to: at + 1, name: words[1], family, method, options: Vec::new() });
            }
        } else if open && !words.is_empty() {
            let stanza = out.last_mut().expect("há um trecho aberto");
            // Linhas vazias e comentários depois da última opção não são do trecho.
            stanza.to = at + 1;
            stanza.options.push(words);
        }
    }
    out
}

impl Stanza<'_> {
    fn all(&self, key: &str) -> Vec<&str> {
        self.options.iter().filter(|o| o[0] == key).filter_map(|o| o.get(1).copied()).collect()
    }

    fn one<T: std::str::FromStr>(&self, key: &str) -> Result<Option<T>, ()> {
        match self.all(key)[..] {
            [] => Ok(None),
            [value] => value.parse().map(Some).map_err(drop),
            _ => Err(()),
        }
    }

    /// Endereço no formato novo (`/24`) ou com `netmask` à parte.
    fn net(&self) -> Option<IpNet> {
        let [address] = self.all("address")[..] else { return None };
        if let Ok(net) = address.parse() {
            return Some(net);
        }
        let ip: IpAddr = address.parse().ok()?;
        let [mask] = self.all("netmask")[..] else { return None };
        match mask.parse::<u8>() {
            Ok(prefix) => IpNet::new(ip, prefix).ok(),
            Err(_) => IpNet::with_netmask(ip, mask.parse().ok()?).ok(),
        }
    }

    fn v4(&self) -> Option<V4> {
        match self.method {
            "manual" => Some(V4::Off),
            "dhcp" => Some(V4::Dhcp),
            "static" => match self.net()? {
                IpNet::V4(address) => Some(V4::Static { address, gateway: self.one("gateway").ok()? }),
                IpNet::V6(_) => None,
            },
            _ => None,
        }
    }

    fn v6(&self) -> Option<V6> {
        match self.method {
            "manual" => Some(V6::Off),
            "auto" => Some(V6::Auto),
            "dhcp" => Some(V6::Dhcp),
            "static" => match self.net()? {
                IpNet::V6(address) => Some(V6::Static { address, gateway: self.one("gateway").ok()? }),
                IpNet::V4(_) => None,
            },
            _ => None,
        }
    }
}

fn enabled(text: &str) -> BTreeSet<&str> {
    let names = |line| match words(line).split_first() {
        Some((first, rest)) if matches!(*first, "auto" | "allow-auto" | "allow-hotplug") => rest.to_vec(),
        _ => Vec::new(),
    };
    text.lines().flat_map(names).collect()
}

pub fn parse(text: &str) -> Vec<Declared> {
    let (stanzas, on) = (stanzas(text), enabled(text));
    let mut names: Vec<&str> = Vec::new();
    for s in &stanzas {
        if s.name != "lo" && !names.contains(&s.name) {
            names.push(s.name);
        }
    }
    let declared = |name: &str| {
        let of = |family: &str| stanzas.iter().filter(|s| s.name == name && s.family == family).collect::<Vec<_>>();
        let (v4, v6) = (of("inet"), of("inet6"));
        // `iface x` sem família é do ifupdown2, e mistura tudo num trecho só.
        let known = stanzas.iter().filter(|s| s.name == name).count() == v4.len() + v6.len();
        let options = || stanzas.iter().filter(|s| s.name == name).flat_map(|s| &s.options);
        let has = |prefix: &str| options().any(|o| o[0].starts_with(prefix));
        let list = |keys: [&str; 2]| {
            let values = options().filter(|o| keys.contains(&o[0])).flat_map(|o| &o[1..]);
            values.filter(|v| **v != "none").map(|v| (*v).to_owned()).collect::<Vec<_>>()
        };
        let mut ports = list(["bridge-ports", "bridge_ports"]);
        ports.extend(list(["bond-slaves", "slaves"]));
        Declared {
            name: name.to_owned(),
            kind: if has("bridge") {
                "bridge"
            } else if has("bond-slaves") || has("slaves") {
                "bond"
            } else if has("vlan") || name.contains('.') {
                "vlan"
            } else {
                "physical"
            },
            ports,
            enabled: on.contains(name),
            v4: match v4[..] {
                _ if !known => None,
                [] => Some(V4::Off),
                [one] => one.v4(),
                _ => None,
            },
            v6: match v6[..] {
                _ if !known => None,
                [] => Some(V6::Off),
                [one] => one.v6(),
                _ => None,
            },
        }
    };
    names.into_iter().map(declared).collect()
}

fn check_v4(address: Ipv4Net, gateway: Option<Ipv4Addr>) -> Result<(), EditError> {
    let ip = address.addr();
    let edge = address.prefix_len() < 31 && (ip == address.network() || ip == address.broadcast());
    if address.prefix_len() == 0
        || edge
        || ip.is_loopback()
        || ip.is_multicast()
        || ip.is_unspecified()
        || ip.is_broadcast()
    {
        return Err(EditError::Address);
    }
    match gateway {
        Some(gateway) if gateway == ip || !address.contains(&gateway) => Err(EditError::Gateway),
        _ => Ok(()),
    }
}

fn check_v6(address: Ipv6Net, gateway: Option<Ipv6Addr>) -> Result<(), EditError> {
    let ip = address.addr();
    if address.prefix_len() == 0 || ip.is_loopback() || ip.is_multicast() || ip.is_unspecified() {
        return Err(EditError::Address);
    }
    // O gateway de IPv6 costuma ser o endereço local do roteador.
    let local = |g: &Ipv6Addr| g.segments()[0] & 0xffc0 == 0xfe80;
    match gateway {
        Some(g) if g == ip || !(local(&g) || address.contains(&g)) => Err(EditError::Gateway),
        _ => Ok(()),
    }
}

fn v4_lines(v4: &V4) -> (&'static str, Vec<String>) {
    match v4 {
        V4::Off => ("manual", Vec::new()),
        V4::Dhcp => ("dhcp", Vec::new()),
        V4::Static { address, gateway } => ("static", fixed(address, gateway.as_ref())),
    }
}

fn v6_lines(v6: &V6) -> (&'static str, Vec<String>) {
    match v6 {
        // Sem isto, o kernel ainda aceitaria o endereço anunciado pelo roteador.
        V6::Off => ("manual", vec!["\taccept-ra 0".into(), "\tautoconf 0".into()]),
        // Com 2, vale também num servidor que repassa pacotes, como o que tem WireGuard.
        V6::Auto => ("auto", vec!["\taccept-ra 2".into(), "\tautoconf 1".into()]),
        V6::Dhcp => ("dhcp", Vec::new()),
        V6::Static { address, gateway } => ("static", fixed(address, gateway.as_ref())),
    }
}

fn fixed(address: &impl ToString, gateway: Option<&impl ToString>) -> Vec<String> {
    let mut lines = vec![format!("\taddress {}", address.to_string())];
    lines.extend(gateway.map(|g| format!("\tgateway {}", g.to_string())));
    lines
}

/// Devolve o arquivo com a interface mudada.
pub fn edit(text: &str, name: &str, on: bool, v4: &V4, v6: &V6) -> Result<String, EditError> {
    let all = parse(text);
    let current = all.iter().find(|d| d.name == name).ok_or(EditError::Unsupported)?;
    let (Some(old4), Some(old6)) = (&current.v4, &current.v6) else { return Err(EditError::Unsupported) };
    if all.iter().any(|d| d.ports.iter().any(|p| p == name)) {
        return Err(EditError::Port);
    }
    let others = || all.iter().filter(|d| d.name != name);
    if let V4::Static { address, gateway } = v4 {
        check_v4(*address, *gateway)?;
        let taken = |d: &Declared| matches!(d.v4, Some(V4::Static { gateway: Some(_), .. }));
        if gateway.is_some() && others().any(taken) {
            return Err(EditError::GatewayTaken);
        }
    }
    if let V6::Static { address, gateway } = v6 {
        check_v6(*address, *gateway)?;
        let taken = |d: &Declared| matches!(d.v6, Some(V6::Static { gateway: Some(_), .. }));
        if gateway.is_some() && others().any(taken) {
            return Err(EditError::GatewayTaken);
        }
    }

    let stanzas = stanzas(text);
    let find = |family: &str| stanzas.iter().find(|s| s.name == name && s.family == family);
    let lines: Vec<&str> = text.lines().collect();
    // Troca o trecho mantendo as opções que não são de endereço, nos lugares delas.
    let rewrite = |stanza: &Stanza<'_>, (method, address): (&str, Vec<String>)| {
        let mut out = vec![format!("iface {name} {} {method}", stanza.family)];
        out.extend(address);
        let kept = lines[stanza.from + 1..stanza.to].iter();
        out.extend(
            kept.filter(|l| words(l).first().is_none_or(|w| !ADDRESS_KEYS.contains(w))).map(|l| (*l).to_owned()),
        );
        out
    };
    let mut changes: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let (first, second) = (find("inet"), find("inet6"));
    match first {
        Some(stanza) if old4 != v4 => changes.push((stanza.from, stanza.to, rewrite(stanza, v4_lines(v4)))),
        None if *v4 != V4::Off => {
            let at = second.ok_or(EditError::Unsupported)?.from;
            let (method, address) = v4_lines(v4);
            let mut new = vec![format!("iface {name} inet {method}")];
            new.extend(address);
            new.push(String::new());
            changes.push((at, at, new));
        }
        _ => {}
    }
    match second {
        Some(stanza) if old6 != v6 => changes.push((stanza.from, stanza.to, rewrite(stanza, v6_lines(v6)))),
        None if *v6 != V6::Off => {
            let at = first.ok_or(EditError::Unsupported)?.to;
            let (method, address) = v6_lines(v6);
            let mut new = vec![String::new(), format!("iface {name} inet6 {method}")];
            new.extend(address);
            changes.push((at, at, new));
        }
        _ => {}
    }
    if on != current.enabled {
        if on {
            let at = [first, second].into_iter().flatten().map(|s| s.from).min().ok_or(EditError::Unsupported)?;
            changes.push((at, at, vec![format!("auto {name}")]));
        } else {
            for (at, line) in lines.iter().enumerate() {
                let words = words(line);
                let starts = words.first().is_some_and(|w| matches!(*w, "auto" | "allow-auto" | "allow-hotplug"));
                if starts && words[1..].contains(&name) {
                    let left: Vec<&str> = words.iter().copied().filter(|w| *w != name).collect();
                    let new = if left.len() > 1 { vec![left.join(" ")] } else { Vec::new() };
                    changes.push((at, at + 1, new));
                }
            }
        }
    }
    // De trás para a frente, para as posições anteriores continuarem valendo.
    changes.sort_by_key(|(from, to, _)| std::cmp::Reverse((*from, *to)));
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    for (from, to, new) in changes {
        out.splice(from..to, new);
    }
    let mut out = out.join("\n");
    out.push('\n');
    Ok(out)
}

/// Troca o endereço do próprio servidor em `/etc/hosts`: o Proxmox exige que o nome dele aponte
/// para um endereço que exista.
pub fn edit_hosts(text: &str, old: IpAddr, new: IpAddr) -> String {
    let swap = |line: &str| match line.split_whitespace().next() {
        Some(first) if first.parse() == Ok(old) => line.replacen(first, &new.to_string(), 1),
        _ => line.to_owned(),
    };
    let mut out = text.lines().map(swap).collect::<Vec<_>>().join("\n");
    out.push('\n');
    out
}
