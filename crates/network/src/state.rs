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

/// Painel dono das cadeias.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    ProxHaven,
    /// WG Manager
    Legacy,
}

impl Owner {
    /// Tabela, cadeia do sistema e cadeia do painel.
    fn hooks(self) -> [(&'static str, &'static str, &'static str); 3] {
        match self {
            Self::ProxHaven => {
                [("filter", "FORWARD", FORWARD), ("nat", "PREROUTING", PRE), ("nat", "POSTROUTING", POST)]
            }
            Self::Legacy => {
                [("filter", "FORWARD", "WGM-FWD"), ("nat", "PREROUTING", "WGM-PRE"), ("nat", "POSTROUTING", "WGM-POST")]
            }
        }
    }
}

/// Entrada de `iptables-restore --noflush` que liga as cadeias de um dono e desliga as do outro.
///
/// Só vale para a máquina no estado lido: remover um gancho que não existe faz a operação falhar.
pub fn hooks_input(now: &Snapshot, owner: Option<Owner>) -> String {
    let mut text = String::new();
    for table in ["filter", "nat"] {
        text.push_str(&format!("*{table}\n"));
        let hooks =
            || [Owner::ProxHaven, Owner::Legacy].into_iter().flat_map(Owner::hooks).filter(|(t, ..)| *t == table);
        for (_, chain, to) in hooks() {
            let hook = format!("{chain} -j {to}");
            for _ in now.chain(chain).filter(|line| line.strip_prefix("-A ") == Some(hook.as_str())) {
                text.push_str(&format!("-D {hook}\n"));
            }
        }
        for (_, chain, to) in owner.into_iter().flat_map(Owner::hooks).filter(|(t, ..)| *t == table) {
            text.push_str(&format!("-I {chain} 1 -j {to}\n"));
        }
        text.push_str("COMMIT\n");
    }
    text
}

/// Recria as cadeias do ProxHaven e ajusta os ganchos, cada tabela de uma vez.
pub fn apply_input(chains: &Chains, now: &Snapshot, owner: Option<Owner>) -> String {
    let hooks = hooks_input(now, owner);
    let part = |table: &str| {
        let start = hooks.find(&format!("*{table}\n")).map_or(0, |i| i + table.len() + 2);
        let end = start + hooks[start..].find("COMMIT\n").unwrap_or(0);
        hooks[start..end].to_owned()
    };
    let lines = |lines: &[String]| lines.iter().map(|l| format!("{l}\n")).collect::<String>();
    format!(
        "*filter\n:{FORWARD} - [0:0]\n-F {FORWARD}\n{}{}COMMIT\n*nat\n:{PRE} - [0:0]\n:{POST} - [0:0]\n-F {PRE}\n-F {POST}\n{}{}{}COMMIT\n",
        lines(&chains.forward),
        part("filter"),
        lines(&chains.pre),
        lines(&chains.post),
        part("nat"),
    )
}

/// O que existe de fato em uma máquina, lido do `iptables-save`.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Regras das tabelas `nat` e `filter`, na ordem.
    rules: Vec<String>,
    ours: HashSet<String>,
    foreign: Vec<ForeignRule>,
    legacy: bool,
}

impl Snapshot {
    pub fn parse(iptables_save: &str) -> Self {
        let mut snapshot = Self::default();
        let mut table = "";
        for line in iptables_save.lines().map(str::trim) {
            if let Some(name) = line.strip_prefix('*') {
                table = name;
            } else if line.starts_with(":WGM-") {
                snapshot.legacy = true;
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

    /// Lê as cadeias do outro painel como se fossem as nossas, para comparar com o que esperamos.
    pub fn parse_as(iptables_save: &str, owner: Owner) -> Self {
        match owner {
            Owner::ProxHaven => Self::parse(iptables_save),
            Owner::Legacy => {
                let others = iptables_save.lines().filter(|line| !line.contains("PXH-"));
                let renamed: Vec<_> = others.map(|l| l.replace("WGM-", "PXH-").replace("wgm:", "pxh:")).collect();
                Self::parse(&renamed.join("\n"))
            }
        }
    }

    /// Painel cujas cadeias estão ligadas. `None` se nenhuma estiver ou se os ganchos estiverem misturados.
    pub fn owner(&self) -> Option<Owner> {
        let linked = |owner: Owner, all: bool| {
            let mut hooks = owner.hooks().into_iter().map(|(_, chain, to)| {
                let hook = format!("-A {chain} -j {to}");
                self.chain(chain).any(|line| line == hook)
            });
            if all { hooks.all(|found| found) } else { hooks.any(|found| found) }
        };
        let only = |owner, other| linked(owner, true) && !linked(other, false);
        match () {
            () if only(Owner::ProxHaven, Owner::Legacy) => Some(Owner::ProxHaven),
            () if only(Owner::Legacy, Owner::ProxHaven) => Some(Owner::Legacy),
            () => None,
        }
    }

    /// As cadeias do WG Manager existem, ligadas ou não.
    /// Algum gancho, nosso ou do WG Manager, está ligado.
    pub fn any_hook(&self) -> bool {
        [Owner::ProxHaven, Owner::Legacy].into_iter().flat_map(Owner::hooks).any(|(_, chain, to)| {
            let hook = format!("-A {chain} -j {to}");
            self.chain(chain).any(|line| line == hook)
        })
    }

    pub fn has_legacy(&self) -> bool {
        self.legacy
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
