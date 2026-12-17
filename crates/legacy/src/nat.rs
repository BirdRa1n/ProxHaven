use crate::{HostRule, Proto};

const MANAGED_CHAIN: &str = "WGM-PRE";

/// Extrai os encaminhamentos (DNAT) da saída de `iptables-save -t nat`.
pub fn parse_nat(iptables_save: &str) -> Vec<HostRule> {
    iptables_save.lines().filter_map(parse_line).flatten().collect()
}

fn parse_line(line: &str) -> Option<Vec<HostRule>> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let after = |flag: &str| words.iter().position(|w| *w == flag).and_then(|i| words.get(i + 1)).copied();
    if after("-j")? != "DNAT" {
        return None;
    }
    let protocol = match after("-p")? {
        "tcp" => Proto::Tcp,
        "udp" => Proto::Udp,
        _ => return None,
    };
    let target = after("--to-destination")?;
    let managed = after("-A")? == MANAGED_CHAIN;
    let ports = after("--dport").or_else(|| after("--dports"))?;
    let rules = ports.split(',').filter_map(|range| {
        let (start, end) = range.split_once(':').unwrap_or((range, range));
        Some(HostRule {
            port: start.parse().ok()?,
            port_end: end.parse().ok()?,
            protocol,
            target: target.to_owned(),
            managed,
        })
    });
    Some(rules.collect())
}
