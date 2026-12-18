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
        } else if let Some(chain) = line.strip_prefix("-X ") {
            let at =
                (start..end).find(|i| lines[*i].starts_with(&format!(":{chain} "))).ok_or(format!("-X {chain}"))?;
            lines.remove(at);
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
    /// Identidade SSH, como `tipo base64`.
    pub identity: Option<String>,
    /// Arquivos de `/etc/wireguard`, por interface.
    pub confs: HashMap<String, String>,
    /// Monta o `wg show` e os endereços a partir dos arquivos, como se as interfaces estivessem ligadas.
    pub live_wireguard: bool,
    /// Com `live_wireguard`, nenhum participante faz contato.
    pub no_handshake: bool,
    /// Volta automática agendada.
    pub armed: bool,
    /// A volta automática já aconteceu (o prazo passou).
    pub fired: bool,
    pub legacy_active: bool,
    /// Demora para responder à leitura do estado, como uma VPS lenta.
    pub slow_read: Option<Duration>,
    /// Sem `systemd-run`: não dá para agendar a volta.
    pub no_timer: bool,
}

/// Valor de uma linha `Nome = valor` do bloco de interface.
fn field<'a>(conf: &'a str, name: &str) -> Option<&'a str> {
    conf.lines().find_map(|l| l.split_once('=').filter(|(n, _)| n.trim() == name).map(|(_, v)| v.trim()))
}

impl Fake {
    fn dump(&self) -> (String, String) {
        if !self.live_wireguard {
            return (self.wireguard.clone(), self.addresses.clone());
        }
        let (mut dump, mut addresses) = (String::new(), self.addresses.clone());
        let mut names: Vec<_> = self.confs.keys().collect();
        names.sort();
        for name in names {
            let conf = &self.confs[name];
            let private = field(conf, "PrivateKey").and_then(network::wg::PrivateKey::parse).expect("PrivateKey");
            let port = field(conf, "ListenPort").unwrap_or("0");
            dump += &format!("{name}\t(none)\t{}\t{port}\toff\n", private.public());
            if let Some(address) = field(conf, "Address") {
                addresses += &format!("9: {name}    inet {address} scope global {name}\n");
            }
            let seen = if self.no_handshake { 0 } else { 4_000_000_000_u64 };
            for block in conf.split("[Peer]").skip(1) {
                let key = field(block, "PublicKey").unwrap();
                let allowed = field(block, "AllowedIPs").unwrap_or("");
                dump += &format!("{name}\t{key}\t(none)\t(none)\t{allowed}\t{seen}\t1\t2\t25\n");
            }
        }
        (dump, addresses)
    }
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
                let (wireguard, addresses) = f.dump();
                let out = format!(
                    "{m}\n{m} rules\n{}{m} sockets\n{}{m} wireguard\n{}{m} addresses\n{}{m} default_route\n{}{m} neighbors\n{}{m} forwarding\n1\n{m} end\n",
                    f.rules, f.sockets, wireguard, addresses, f.route, f.neighbors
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
            Script::Legacy(action) => {
                use helper::run::LegacyAction;
                match action {
                    LegacyAction::Stop => f.legacy_active = false,
                    LegacyAction::Start => f.legacy_active = true,
                    LegacyAction::Status => {}
                }
                ok(if f.legacy_active { "active\n" } else { "inactive\n" })
            }
            Script::Arm { .. } => {
                if f.no_timer {
                    return Err(RunError::Failed(Output { code: 1, stdout: String::new(), stderr: String::new() }));
                }
                f.armed = true;
                ok("")
            }
            Script::Disarm => {
                let armed = std::mem::take(&mut f.armed) && !f.fired;
                ok(if armed { "disarmed\n" } else { "fired\n" })
            }
            Script::Rollback => {
                f.armed = false;
                let snapshot = network::Snapshot::parse(&f.rules);
                let owner = snapshot.has_legacy().then_some(network::Owner::Legacy);
                f.rules = restore(&f.rules, &network::hooks_input(&snapshot, owner)).expect("volta");
                ok("")
            }
            Script::Backup => ok(&format!("#pxh:b\n#pxh:b rules\n{}#pxh:b end\n", f.rules)),
            Script::ReadWireguard(name) => match f.confs.get(name.as_str()) {
                Some(conf) => ok(conf),
                None => Err(RunError::Failed(Output { code: 1, stdout: String::new(), stderr: "sem arquivo".into() })),
            },
            Script::WriteWireguard { iface, text } => {
                if !f.confs.contains_key(iface.as_str()) {
                    return Err(RunError::Failed(Output {
                        code: 1,
                        stdout: String::new(),
                        stderr: "sem arquivo".into(),
                    }));
                }
                f.confs.insert(iface.as_str().into(), text.expose().into());
                ok("")
            }
            Script::InstallWireguard { iface, text, .. } => {
                f.confs.insert(iface.as_str().into(), text.expose().into());
                ok("")
            }
            Script::RemoveWireguard(iface) => {
                f.confs.remove(iface.as_str());
                ok("")
            }
            _ => ok(""),
        }
    }
}

impl Runner for FakeMachine {
    fn run<'a>(&'a self, script: &'a Script, _limit: Duration) -> Run<'a> {
        Box::pin(async move {
            let slow = self.with(|f| f.slow_read);
            if let (Some(wait), Script::ReadState) = (slow, script) {
                tokio::time::sleep(wait).await;
            }
            self.answer(script)
        })
    }
}

#[derive(Clone, Default)]
pub struct FakeMachines {
    pub host: FakeMachine,
    pub vps: Arc<Mutex<HashMap<String, FakeMachine>>>,
    pub guests: Arc<Mutex<HashMap<u32, String>>>,
    pub reach: Arc<Mutex<Option<Reach>>>,
    /// As portas deixam de responder quando a VPS passa às cadeias do ProxHaven.
    pub break_on_swap: Arc<Mutex<bool>>,
    /// Testes de porta em andamento, e o máximo ao mesmo tempo.
    pub reaching: Arc<Mutex<(usize, usize)>>,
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
        let machine = found.unwrap_or_else(|| FakeMachine::new(Fake { silent: true, ..Fake::default() }));
        Arc::new(Door { machine, host_key: access.host_key })
    }

    fn reach<'a>(&'a self, _host: &'a Hostname, _port: PortNumber) -> Probe<'a> {
        let swapped = self.vps.lock().unwrap().values().any(|m| m.rules().contains("-A PREROUTING -j PXH-PRE"));
        let broken = *self.break_on_swap.lock().unwrap() && swapped;
        let reach = if broken { Reach::Closed } else { self.reach.lock().unwrap().unwrap_or(Reach::Open) };
        Box::pin(async move {
            {
                let mut count = self.reaching.lock().unwrap();
                count.0 += 1;
                count.1 = count.1.max(count.0);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
            self.reaching.lock().unwrap().0 -= 1;
            reach
        })
    }

    fn guest_conf(&self, vmid: u32) -> Option<String> {
        self.guests.lock().unwrap().get(&vmid).cloned()
    }

    fn guest_confs(&self) -> Vec<(u32, String)> {
        self.guests.lock().unwrap().iter().map(|(k, v)| (*k, v.clone())).collect()
    }
}

/// Entrada por SSH: confere a identidade antes de rodar qualquer coisa.
struct Door {
    machine: FakeMachine,
    host_key: Option<String>,
}

impl Runner for Door {
    fn run<'a>(&'a self, script: &'a Script, limit: Duration) -> Run<'a> {
        let identity = self.machine.with(|f| f.identity.clone());
        match (identity, &self.host_key) {
            (Some(key), None) => Box::pin(async move { Err(RunError::HostKeyUnknown { key }) }),
            (Some(key), Some(trusted)) if key != *trusted => Box::pin(async { Err(RunError::HostKeyChanged) }),
            _ => self.machine.run(script, limit),
        }
    }
}
