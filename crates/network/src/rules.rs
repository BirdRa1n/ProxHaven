use std::net::Ipv4Addr;

use crate::{Iface, Path, PortNumber, Proto, Protocol};

pub const PRE: &str = "PXH-PRE";
pub const POST: &str = "PXH-POST";
pub const FORWARD: &str = "PXH-FWD";

/// Uma porta pública e o seu destino.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    pub id: i64,
    pub port: PortNumber,
    pub protocol: Protocol,
    pub path: Path,
    pub target: Ipv4Addr,
    pub target_port: PortNumber,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpsNet {
    pub public: Iface,
    pub wg: Iface,
    /// Endereço do servidor Proxmox no túnel.
    pub gateway: Option<Ipv4Addr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostNet {
    pub wg: Iface,
    pub lan: Iface,
}

/// Conteúdo das cadeias do ProxHaven, no formato do `iptables-save`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chains {
    pub pre: Vec<String>,
    pub post: Vec<String>,
    pub forward: Vec<String>,
}

impl Chains {
    fn new() -> Self {
        let established = format!("-A {FORWARD} -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT");
        Self { pre: Vec::new(), post: Vec::new(), forward: vec![established] }
    }

    fn add(&mut self, rule: &Forward, from: &Iface, to: &Iface, target: (Ipv4Addr, PortNumber), pin_source: bool) {
        let (ip, target_port) = target;
        let source = if pin_source { format!("-i {from} ") } else { String::new() };
        for proto in rule.protocol.each() {
            let p = match proto {
                Proto::Tcp => "tcp",
                Proto::Udp => "udp",
            };
            let tag = format!("-m comment --comment \"pxh:{}\"", rule.id);
            let hit = format!("-p {p} -m {p} --dport {target_port} {tag}");
            self.pre.push(format!(
                "-A {PRE} -i {from} -p {p} -m {p} --dport {} {tag} -j DNAT --to-destination {ip}:{target_port}",
                rule.port
            ));
            self.post.push(format!("-A {POST} -d {ip}/32 -o {to} {hit} -j MASQUERADE"));
            self.forward.push(format!("-A {FORWARD} -d {ip}/32 {source}-o {to} {hit} -j ACCEPT"));
        }
    }

    pub(crate) fn lines(&self) -> impl Iterator<Item = &String> {
        self.pre.iter().chain(&self.post).chain(&self.forward)
    }
}

/// Regras da VPS: da internet para a máquina ou para o servidor Proxmox.
pub fn vps_chains(rules: &[Forward], net: &VpsNet) -> Chains {
    let mut chains = Chains::new();
    for rule in rules.iter().filter(|r| r.enabled) {
        let target = match rule.path {
            Path::Direct => Some((rule.target, rule.target_port)),
            Path::Host => net.gateway.map(|gateway| (gateway, rule.port)),
        };
        if let Some(target) = target {
            chains.add(rule, &net.public, &net.wg, target, false);
        }
    }
    chains
}

/// Regras do servidor Proxmox: do túnel para a rede local.
pub fn host_chains(rules: &[(Forward, HostNet)]) -> Chains {
    let mut chains = Chains::new();
    for (rule, net) in rules.iter().filter(|(r, _)| r.enabled && r.path == Path::Host) {
        chains.add(rule, &net.wg, &net.lan, (rule.target, rule.target_port), true);
    }
    chains
}

/// Entrada de `iptables-restore --noflush`: recria só as nossas cadeias, cada tabela de uma vez.
pub fn restore_input(chains: &Chains) -> String {
    let mut text = format!("*nat\n:{PRE} - [0:0]\n:{POST} - [0:0]\n-F {PRE}\n-F {POST}\n");
    let mut push = |line: &str| {
        text.push_str(line);
        text.push('\n');
    };
    chains.pre.iter().chain(&chains.post).for_each(|line| push(line));
    push("COMMIT");
    push("*filter");
    push(&format!(":{FORWARD} - [0:0]"));
    push(&format!("-F {FORWARD}"));
    chains.forward.iter().for_each(|line| push(line));
    push("COMMIT");
    text
}
