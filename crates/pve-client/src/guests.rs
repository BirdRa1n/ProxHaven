use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{PveClient, PveError, Ticket};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GuestKind {
    Lxc,
    Qemu,
}

impl GuestKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lxc => "lxc",
            Self::Qemu => "qemu",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GuestRef {
    pub node: String,
    pub kind: GuestKind,
    pub vmid: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Guest {
    #[serde(flatten)]
    pub id: GuestRef,
    pub name: String,
    pub running: bool,
    /// Fração dos núcleos da máquina, de 0 a 1.
    pub cpu: f64,
    pub cores: f64,
    pub mem: u64,
    pub mem_max: u64,
    /// `None` quando o Proxmox não sabe: VMs e containers desligados.
    pub disk: Option<u64>,
    pub disk_max: u64,
    pub uptime: u64,
    pub template: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Storage {
    pub node: String,
    pub name: String,
    pub used: u64,
    pub total: u64,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Node {
    pub name: String,
    pub online: bool,
    pub cpu: f64,
    pub threads: u32,
    pub mem: u64,
    /// Zero quando a conta não pode ver o consumo do servidor.
    pub mem_max: u64,
    pub uptime: u64,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuestDetail {
    pub ip: Option<String>,
    pub os: String,
    pub storage: Option<String>,
    pub onboot: bool,
}

#[derive(Deserialize)]
struct Resource {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    node: String,
    vmid: Option<u32>,
    name: Option<String>,
    storage: Option<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    cpu: f64,
    #[serde(default)]
    maxcpu: f64,
    #[serde(default)]
    mem: u64,
    #[serde(default)]
    maxmem: u64,
    #[serde(default)]
    disk: u64,
    #[serde(default)]
    maxdisk: u64,
    #[serde(default)]
    uptime: u64,
    #[serde(default)]
    template: u8,
}

impl Resource {
    fn into_guest(self, kind: GuestKind) -> Option<Guest> {
        let vmid = self.vmid?;
        Some(Guest {
            id: GuestRef { node: self.node, kind, vmid },
            name: self.name.unwrap_or_else(|| vmid.to_string()),
            running: self.status == "running",
            cpu: self.cpu,
            cores: self.maxcpu,
            mem: self.mem,
            mem_max: self.maxmem,
            disk: (self.disk > 0).then_some(self.disk),
            disk_max: self.maxdisk,
            uptime: self.uptime,
            template: self.template != 0,
        })
    }
}

impl PveClient {
    /// Servidores, máquinas e storages que a conta pode ver.
    pub async fn resources(&self, ticket: &Ticket) -> Result<(Vec<Node>, Vec<Guest>, Vec<Storage>), PveError> {
        #[derive(Deserialize)]
        struct Version {
            version: String,
        }
        let (resources, version) = tokio::try_join!(
            self.get::<Vec<Resource>>(Some(ticket), &["cluster", "resources"], &[]),
            self.get::<Version>(Some(ticket), &["version"], &[]),
        )?;
        let (mut nodes, mut guests, mut storages) = (Vec::new(), Vec::new(), Vec::new());
        for r in resources {
            match r.kind.as_str() {
                "node" => nodes.push(Node {
                    name: r.node,
                    online: r.status == "online",
                    cpu: r.cpu,
                    threads: r.maxcpu as u32,
                    mem: r.mem,
                    mem_max: r.maxmem,
                    uptime: r.uptime,
                    version: version.version.clone(),
                }),
                "lxc" => guests.extend(r.into_guest(GuestKind::Lxc)),
                "qemu" => guests.extend(r.into_guest(GuestKind::Qemu)),
                "storage" => storages.push(Storage {
                    node: r.node,
                    name: r.storage.unwrap_or_default(),
                    used: r.disk,
                    total: r.maxdisk,
                    active: r.status == "available",
                }),
                _ => {}
            }
        }
        nodes.sort_by(|a, b| a.name.cmp(&b.name));
        guests.sort_by_key(|g| g.id.vmid);
        Ok((nodes, guests, storages))
    }

    pub async fn guest_detail(&self, ticket: &Ticket, guest: &GuestRef) -> Result<GuestDetail, PveError> {
        let config: HashMap<String, Value> = self.get(Some(ticket), &guest.path(&["config"]), &[]).await?;
        let text = |key: &str| config.get(key).and_then(Value::as_str);
        Ok(GuestDetail {
            ip: self.guest_ip(ticket, guest).await.or_else(|| fixed_ip(guest.kind, &config)),
            os: text("ostype").unwrap_or_default().to_owned(),
            storage: match guest.kind {
                GuestKind::Lxc => text("rootfs").and_then(storage_of),
                GuestKind::Qemu => boot_storage(&config),
            },
            onboot: config.get("onboot").is_some_and(|v| v == 1 || v == "1"),
        })
    }

    /// O endereço é informativo: sem agente, desligada ou sem permissão, fica vazio.
    async fn guest_ip(&self, ticket: &Ticket, guest: &GuestRef) -> Option<String> {
        match guest.kind {
            GuestKind::Lxc => {
                #[derive(Deserialize)]
                struct Interface {
                    name: String,
                    inet: Option<String>,
                }
                let list: Option<Vec<Interface>> =
                    self.get(Some(ticket), &guest.path(&["interfaces"]), &[]).await.ok()?;
                let list = list?.into_iter().filter_map(|i| Some((i.name, i.inet?)));
                pick_address(list.map(|(name, ip)| (name, ip.split('/').next().unwrap_or_default().to_owned())))
            }
            GuestKind::Qemu => {
                #[derive(Deserialize)]
                struct Reply {
                    result: Vec<Interface>,
                }
                #[derive(Deserialize)]
                struct Interface {
                    name: String,
                    #[serde(rename = "ip-addresses", default)]
                    addresses: Vec<Address>,
                }
                #[derive(Deserialize)]
                struct Address {
                    #[serde(rename = "ip-address-type")]
                    kind: String,
                    #[serde(rename = "ip-address")]
                    ip: String,
                }
                let reply: Reply =
                    self.get(Some(ticket), &guest.path(&["agent", "network-get-interfaces"]), &[]).await.ok()?;
                pick_address(
                    reply
                        .result
                        .into_iter()
                        .filter_map(|i| Some((i.name, i.addresses.into_iter().find(|a| a.kind == "ipv4")?.ip))),
                )
            }
        }
    }
}

impl GuestRef {
    /// Segmentos `nodes/{nó}/{tipo}/{vmid}/...`.
    pub(crate) fn path(&self, rest: &[&str]) -> Vec<String> {
        let mut path = vec!["nodes".into(), self.node.clone(), self.kind.as_str().into(), self.vmid.to_string()];
        path.extend(rest.iter().map(|s| (*s).to_owned()));
        path
    }
}

/// Endereço fixo da configuração, para containers desligados.
fn fixed_ip(kind: GuestKind, config: &HashMap<String, Value>) -> Option<String> {
    let net = config.get("net0").filter(|_| kind == GuestKind::Lxc)?.as_str()?;
    let ip = net.split(',').find_map(|option| option.strip_prefix("ip="))?.split('/').next()?;
    ip.parse::<std::net::Ipv4Addr>().ok().map(|ip| ip.to_string())
}

/// Primeira interface de rede de verdade; as criadas por Docker, VPNs e pontes só em último caso.
fn pick_address(interfaces: impl Iterator<Item = (String, String)>) -> Option<String> {
    const PHYSICAL: [&str; 3] = ["eth", "en", "net"];
    let usable: Vec<_> = interfaces.filter(|(_, ip)| !ip.is_empty() && !ip.starts_with("127.")).collect();
    let physical = usable.iter().find(|(name, _)| PHYSICAL.iter().any(|p| name.starts_with(p)));
    physical.or(usable.first()).map(|(_, ip)| ip.clone())
}

/// `dados:vm-201-disk-0,size=20G` → `dados`
fn storage_of(volume: &str) -> Option<String> {
    let (storage, _) = volume.split_once(':')?;
    (!storage.contains('/')).then(|| storage.to_owned())
}

fn boot_storage(config: &HashMap<String, Value>) -> Option<String> {
    let text = |key: &str| config.get(key).and_then(Value::as_str);
    let order = text("boot").and_then(|b| b.split(',').find_map(|p| p.strip_prefix("order=")));
    let fallback = ["scsi0", "virtio0", "sata0", "ide0"];
    let candidates = order.into_iter().flat_map(|o| o.split(';')).chain(text("bootdisk")).chain(fallback);
    candidates
        .filter_map(text)
        .filter(|volume| !volume.contains("media=cdrom") && !volume.starts_with("none"))
        .find_map(|volume| if volume.contains("bridge=") { None } else { storage_of(volume) })
}
