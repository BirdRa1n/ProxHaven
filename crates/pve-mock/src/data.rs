use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::State;

pub const GIB: u64 = 1 << 30;

#[derive(Debug, Clone)]
pub struct MockGuest {
    /// `lxc` ou `qemu`, como na API.
    pub kind: &'static str,
    pub name: String,
    pub running: bool,
    pub onboot: bool,
    pub template: bool,
    pub cpu: f64,
    pub cores: u32,
    pub mem: u64,
    pub mem_max: u64,
    pub disk: u64,
    pub disk_max: u64,
    pub ip: Option<String>,
    /// Valor de `ip=` em `net0`, só para containers.
    pub fixed_ip: Option<String>,
    pub agent: bool,
}

#[derive(Debug, Clone)]
pub struct MockStorage {
    pub name: String,
    pub used: u64,
    pub total: u64,
}

#[derive(Debug)]
pub struct MockTask {
    pub vmid: u32,
    pub action: String,
    /// Ordem de criação, que dá o horário de início.
    pub serial: u32,
    pub polls_left: u32,
    pub error: Option<String>,
}

pub fn initial_state() -> State {
    let guest = |kind, name: &str, running, mem, disk, ip: Option<&str>| MockGuest {
        kind,
        name: name.into(),
        running,
        onboot: running,
        template: false,
        cpu: if running { 0.154 } else { 0.0 },
        cores: 2,
        mem: if running { mem } else { 0 },
        mem_max: 4 * GIB,
        disk,
        disk_max: 20 * GIB,
        ip: ip.map(Into::into),
        fixed_ip: None,
        agent: false,
    };
    State {
        guests: BTreeMap::from([
            (201, guest("lxc", "web-demo", true, GIB, 5 * GIB, Some("192.0.2.21"))),
            (202, guest("lxc", "db-demo", false, 0, 0, None)),
            (301, guest("qemu", "vm-demo", true, 2 * GIB, 0, Some("192.0.2.31"))),
        ]),
        storages: vec![
            MockStorage { name: "local".into(), used: 30 * GIB, total: 100 * GIB },
            MockStorage { name: "dados".into(), used: 120 * GIB, total: 500 * GIB },
        ],
        offline: false,
        refuse_renewal: false,
        refuse_tickets: false,
        task_error: None,
        task_polls: 1,
        calls: Vec::new(),
        tickets: HashMap::new(),
        tasks: HashMap::new(),
        consoles: HashMap::new(),
        serial: 0,
    }
}

impl State {
    pub(crate) fn next(&mut self) -> u32 {
        self.serial += 1;
        self.serial
    }

    pub(crate) fn resources(&self, user: &str) -> Value {
        let admin = user != "viewer@pve";
        let mut out = Vec::new();
        if admin {
            out.push(json!({
                "type": "node", "id": "node/pve", "node": "pve", "status": "online",
                "cpu": 0.05, "maxcpu": 8, "mem": 8 * GIB, "maxmem": 32 * GIB,
                "disk": 30 * GIB, "maxdisk": 70 * GIB, "uptime": 86400,
            }));
        } else {
            // Sem Sys.Audit o Proxmox informa o nó, mas não o consumo.
            out.push(json!({ "type": "node", "id": "node/pve", "node": "pve", "status": "online" }));
        }
        for (vmid, g) in &self.guests {
            if !admin && *vmid != 201 {
                continue;
            }
            out.push(json!({
                "type": g.kind, "id": format!("{}/{vmid}", g.kind), "node": "pve", "vmid": vmid,
                "name": g.name, "status": if g.running { "running" } else { "stopped" },
                "cpu": g.cpu, "maxcpu": g.cores, "mem": g.mem, "maxmem": g.mem_max,
                "disk": g.disk, "maxdisk": g.disk_max, "uptime": if g.running { 3600 } else { 0 },
                "template": u8::from(g.template),
            }));
        }
        if admin {
            for s in &self.storages {
                out.push(json!({
                    "type": "storage", "id": format!("storage/pve/{}", s.name), "node": "pve",
                    "storage": s.name, "status": "available", "disk": s.used, "maxdisk": s.total,
                    "shared": 0, "plugintype": "dir", "content": "rootdir,images",
                }));
            }
            out.push(json!({ "type": "network", "id": "network/pve/zone/localnetwork", "node": "pve" }));
        }
        Value::Array(out)
    }
}

/// 1440 amostras no período pedido, uma por minuto num dia, como no Proxmox 9, com uma falha no meio.
pub fn history(node: bool, running: bool, timeframe: Option<&str>) -> Value {
    let step = match timeframe {
        Some("week") => 7 * 60,
        Some("month") => 30 * 60,
        _ => 60,
    };
    let start = 1_797_440_880_i64;
    let samples = (0..1440).map(|i| {
        let time = start + i * step;
        if !running || (700..710).contains(&i) {
            return json!({ "time": time, "maxcpu": 2, "maxmem": 4 * GIB });
        }
        let mem = if node { "memused" } else { "mem" };
        json!({
            "time": time, "cpu": 0.10 + (i % 60) as f64 / 1000.0, mem: GIB as f64 + i as f64,
            "netin": 1000.5, "netout": 500.25, "maxcpu": 2,
        })
    });
    Value::Array(samples.collect())
}
