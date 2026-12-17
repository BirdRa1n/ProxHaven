use std::collections::{BTreeSet, HashSet};
use std::ops::RangeInclusive;

use crate::rules::{Chains, FORWARD, POST, PRE};
use crate::{PortNumber, Proto, Protocol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleState {
    Active,
    Partial,
    Missing,
    Disabled,
}

/// Encaminhamento que não foi criado pelo ProxHaven nem pelo WG Manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignRule {
    /// Linha como no `iptables-save`.
    pub line: String,
    pub iface: Option<String>,
    /// `None` vale para todos.
    pub protocol: Option<Proto>,
    pub ports: Vec<RangeInclusive<u16>>,
    pub target: String,
}

impl ForeignRule {
    pub fn covers(&self, port: PortNumber, protocol: Protocol) -> bool {
        self.protocol.is_none_or(|p| protocol.each().contains(&p))
            && self.ports.iter().any(|range| range.contains(&port.get()))
    }
}

/// O que existe de fato em uma máquina, lido do `iptables-save`.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Regras das tabelas `nat` e `filter`, na ordem.
    rules: Vec<String>,
    ours: HashSet<String>,
    foreign: Vec<ForeignRule>,
}

impl Snapshot {
    pub fn parse(iptables_save: &str) -> Self {
        let mut snapshot = Self::default();
        let mut table = "";
        for line in iptables_save.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('*') {
                table = name;
            } else if line.starts_with("-A ") && matches!(table, "nat" | "filter") {
                snapshot.rules.push(line.to_owned());
                if line.starts_with("-A PXH-") {
                    snapshot.ours.insert(normal(line));
                }
                snapshot.foreign.extend(foreign(line).filter(|_| table == "nat"));
            }
        }
        snapshot
    }

    /// Linhas de uma cadeia, na ordem em que valem.
    pub fn chain<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.rules.iter().map(String::as_str).filter(move |line| line.split(' ').nth(1) == Some(name))
    }

    /// As cadeias têm efeito: estão ligadas e nada as antecede pegando o tráfego.
    pub fn hooked(&self) -> bool {
        self.jumps("PREROUTING", PRE, &["DNAT", "REDIRECT"])
            && self.jumps("POSTROUTING", POST, &[])
            && self.jumps("FORWARD", FORWARD, &["DROP", "REJECT"])
    }

    fn jumps(&self, chain: &str, to: &str, rivals: &[&str]) -> bool {
        let hook = format!("-A {chain} -j {to}");
        for line in self.chain(chain) {
            if line == hook {
                return true;
            }
            if after(&line.split(' ').collect::<Vec<_>>(), "-j").is_some_and(|action| rivals.contains(&action)) {
                return false;
            }
        }
        false
    }

    pub fn state_of(&self, expected: &Chains, id: i64, enabled: bool) -> RuleState {
        let tag = format!("pxh:{id}");
        if !enabled {
            let left = self.ours.iter().any(|line| line.split(' ').any(|word| word == tag));
            return if left { RuleState::Partial } else { RuleState::Disabled };
        }
        let lines: Vec<_> = expected.lines().map(|l| normal(l)).filter(|l| l.split(' ').any(|w| w == tag)).collect();
        let found = lines.iter().filter(|line| self.ours.contains(*line)).count();
        match found {
            0 => RuleState::Missing,
            _ if !self.hooked() => RuleState::Missing,
            n if n == lines.len() => RuleState::Active,
            _ => RuleState::Partial,
        }
    }

    /// Regras nossas que não deveriam mais existir.
    pub fn unexpected(&self, expected: &Chains) -> Vec<i64> {
        let wanted: HashSet<_> = expected.lines().map(|l| normal(l)).collect();
        let extra = self.ours.iter().filter(|line| !wanted.contains(*line));
        let ids = extra.filter_map(|line| line.split(' ').find_map(|word| word.strip_prefix("pxh:")?.parse().ok()));
        ids.collect::<BTreeSet<_>>().into_iter().collect()
    }

    pub fn foreign(&self) -> &[ForeignRule] {
        &self.foreign
    }
}

/// O modo `nf_tables` omite as aspas dos comentários.
fn normal(line: &str) -> String {
    line.replace('"', "").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn after<'a>(words: &[&'a str], flag: &str) -> Option<&'a str> {
    words.iter().position(|w| *w == flag).and_then(|i| words.get(i + 1)).copied()
}

fn foreign(line: &str) -> Option<ForeignRule> {
    let words: Vec<_> = line.split_whitespace().collect();
    let chain = words.get(1)?;
    if ["PXH-", "WGM-", "DOCKER", "ts-"].iter().any(|prefix| chain.starts_with(prefix))
        || after(&words, "-j")? != "DNAT"
    {
        return None;
    }
    let negated = |flag: &str| words.windows(2).any(|w| w == ["!", flag]);
    let protocol = match after(&words, "-p").filter(|_| !negated("-p")) {
        None => None,
        Some("tcp") => Some(Proto::Tcp),
        Some("udp") => Some(Proto::Udp),
        Some(_) => return None,
    };
    let ports = match after(&words, "--dport").or_else(|| after(&words, "--dports")) {
        Some(list) if !negated("--dport") && !negated("--dports") => {
            list.split(',').map(range).collect::<Option<Vec<_>>>().unwrap_or_else(every_port)
        }
        _ => every_port(),
    };
    Some(ForeignRule {
        line: line.to_owned(),
        iface: after(&words, "-i").map(str::to_owned),
        protocol,
        ports,
        target: after(&words, "--to-destination")?.to_owned(),
    })
}

/// Na dúvida, a regra conta como dona de todas as portas.
fn every_port() -> Vec<RangeInclusive<u16>> {
    std::iter::once(1..=u16::MAX).collect()
}

fn range(text: &str) -> Option<RangeInclusive<u16>> {
    let (start, end) = text.split_once(':').unwrap_or((text, text));
    Some(start.parse().ok()?..=end.parse().ok()?)
}
