//! Máquinas simuladas: um `iptables` em memória que entende a entrada do `iptables-restore`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use helper::net::{Access, Machines, Probe};
use helper::run::{Output, Run, RunError, Runner, Script};
use network::{Hostname, PortNumber};
use protocol::network::Reach;

pub const EMPTY_RULES: &str =
    "*nat\n:PREROUTING ACCEPT [0:0]\n:POSTROUTING ACCEPT [0:0]\nCOMMIT\n*filter\n:FORWARD DROP [0:0]\nCOMMIT\n";

/// Aplica a entrada como o `iptables-restore --noflush`: cada tabela de uma vez, tudo ou nada.
pub fn restore(save: &str, input: &str) -> Result<String, String> {
    let mut lines: Vec<String> = save.lines().map(Into::into).collect();
    let mut table = String::new();
    for line in input.lines() {
        let bounds = |lines: &[String], table: &str| {
            let start = lines.iter().position(|l| *l == format!("*{table}")).ok_or("tabela")?;
            let end = start + lines[start..].iter().position(|l| l == "COMMIT").ok_or("COMMIT")?;
            Ok::<_, String>((start, end))
        };
        if let Some(name) = line.strip_prefix('*') {
            table = name.into();
            if bounds(&lines, &table).is_err() {
                lines.push(format!("*{table}"));
                lines.push("COMMIT".into());
            }
            continue;
        }
        let (start, end) = bounds(&lines, &table)?;
        if line == "COMMIT" {
            continue;
        } else if let Some(decl) = line.strip_prefix(':') {
            let chain = decl.split_whitespace().next().unwrap();
            if !lines[start..end].iter().any(|l| l.starts_with(&format!(":{chain} "))) {
                lines.insert(start + 1, line.into());
            }
        } else if let Some(chain) = line.strip_prefix("-F ") {
            let prefix = format!("-A {chain} ");
            let mut i = start;
            let mut stop = end;
            while i < stop {
                if lines[i].starts_with(&prefix) {
                    lines.remove(i);
                    stop -= 1;
                } else {
                    i += 1;
                }
            }
        } else if line.starts_with("-A ") {
            lines.insert(end, line.into());
        } else if let Some(rule) = line.strip_prefix("-D ") {
            let at = (start..end).find(|i| lines[*i] == format!("-A {rule}")).ok_or(format!("-D {rule}"))?;
            lines.remove(at);
        } else if let Some(rest) = line.strip_prefix("-I ") {
            let (chain, rule) = rest.split_once(" 1 ").ok_or("-I")?;
            let prefix = format!("-A {chain} ");
            let at = (start..end).find(|i| lines[*i].starts_with(&prefix)).unwrap_or(end);
            lines.insert(at, format!("-A {chain} {rule}"));
        } else {
            return Err(format!("linha desconhecida: {line}"));
        }
    }
    Ok(lines.join("\n") + "\n")
}

#[derive(Default)]
pub struct Fake {
    pub rules: String,
    pub sockets: String,
    pub wireguard: String,
    pub addresses: String,
    pub route: String,
    pub neighbors: String,
    pub silent: bool,
    pub refuse_apply: bool,
    pub calls: Vec<String>,
    pub persisted: usize,
}

#[derive(Clone, Default)]
pub struct FakeMachine(pub Arc<Mutex<Fake>>);

impl FakeMachine {
    pub fn new(f: Fake) -> Self {
        Self(Arc::new(Mutex::new(f)))
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Fake) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    pub fn rules(&self) -> String {
        self.with(|f| f.rules.clone())
    }

    fn answer(&self, script: &Script) -> Result<Output, RunError> {
        let ok = |stdout: &str| Ok(Output { code: 0, stdout: stdout.into(), stderr: String::new() });
        let mut f = self.0.lock().unwrap();
        if f.silent {
            return Err(RunError::Unreachable);
        }
        f.calls.push(format!("{script:?}").split([' ', '(', '{']).next().unwrap().to_owned());
        match script {
            Script::ReadState => {
                let m = "#pxh:t";
                let out = format!(
                    "{m}\n{m} rules\n{}{m} sockets\n{}{m} wireguard\n{}{m} addresses\n{}{m} default_route\n{}{m} neighbors\n{}{m} forwarding\n1\n{m} end\n",
                    f.rules, f.sockets, f.wireguard, f.addresses, f.route, f.neighbors
                );
                ok(&out)
            }
            Script::ApplyChains(input) => {
                if f.refuse_apply {
                    return Err(RunError::Failed(Output { code: 1, stdout: String::new(), stderr: "recusado".into() }));
                }
                match restore(&f.rules, input) {
                    Ok(rules) => {
                        f.rules = rules;
                        ok("")
                    }
                    Err(e) => Err(RunError::Failed(Output { code: 2, stdout: String::new(), stderr: e })),
                }
            }
            Script::Persist => {
                f.persisted += 1;
                ok("saved\n")
            }
            Script::Legacy(_) => ok("inactive\n"),
            _ => ok(""),
        }
    }
}

impl Runner for FakeMachine {
    fn run<'a>(&'a self, script: &'a Script, _limit: Duration) -> Run<'a> {
        Box::pin(async move { self.answer(script) })
    }
}

#[derive(Clone, Default)]
pub struct FakeMachines {
    pub host: FakeMachine,
    pub vps: Arc<Mutex<HashMap<String, FakeMachine>>>,
    pub guests: Arc<Mutex<HashMap<u32, String>>>,
    pub reach: Arc<Mutex<Option<Reach>>>,
}

impl FakeMachines {
    pub fn add_vps(&self, host: &str, machine: FakeMachine) {
        self.vps.lock().unwrap().insert(host.into(), machine);
    }
}

impl Machines for FakeMachines {
    fn host(&self) -> Arc<dyn Runner> {
        Arc::new(self.host.clone())
    }

    fn vps(&self, access: Access) -> Arc<dyn Runner> {
        let found = self.vps.lock().unwrap().get(access.host.as_str()).cloned();
        Arc::new(found.unwrap_or_else(|| FakeMachine::new(Fake { silent: true, ..Fake::default() })))
    }

    fn reach<'a>(&'a self, _host: &'a Hostname, _port: PortNumber) -> Probe<'a> {
        let reach = self.reach.lock().unwrap().unwrap_or(Reach::Open);
        Box::pin(async move { reach })
    }

    fn guest_conf(&self, vmid: u32) -> Option<String> {
        self.guests.lock().unwrap().get(&vmid).cloned()
    }
}
