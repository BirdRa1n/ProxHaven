use network::Name;
use protocol::network::{Grant, TunnelState};
use pve_client::Secret;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::http::Call;
use crate::{CfError, Cloudflare, Ingress};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tunnel {
    pub id: String,
    pub name: String,
    pub state: TunnelState,
    /// `false` quando os endereços vêm de um arquivo na máquina, e não do Cloudflare.
    pub remote: bool,
}

#[derive(Deserialize)]
struct RawTunnel {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    status: String,
    config_src: Option<String>,
    deleted_at: Option<String>,
}

impl From<RawTunnel> for Tunnel {
    fn from(raw: RawTunnel) -> Self {
        let state = match raw.status.as_str() {
            "healthy" => TunnelState::Healthy,
            "degraded" => TunnelState::Degraded,
            "down" => TunnelState::Down,
            "inactive" => TunnelState::Inactive,
            _ => TunnelState::Unknown,
        };
        Self { id: raw.id, name: raw.name, state, remote: raw.config_src.as_deref() == Some("cloudflare") }
    }
}

impl Cloudflare {
    /// Permissões que faltam ao token. Não altera nada.
    ///
    /// Nem sempre é possível saber se o token só lê: nos túneis, isso exige que já exista um; no DNS,
    /// que a API informe as permissões da zona. Na dúvida, a falta só aparece ao gravar.
    pub async fn missing_grants(&self) -> Result<Vec<Grant>, CfError> {
        let mut missing = Vec::new();
        for (grant, check) in [(Grant::Tunnels, self.can_edit_tunnels().await), (Grant::Dns, self.can_edit_dns().await)]
        {
            match check {
                Ok(true) => {}
                Ok(false) | Err(CfError::Denied(_)) => missing.push(grant),
                Err(error) => return Err(error),
            }
        }
        Ok(missing)
    }

    /// O token de um túnel só é entregue a quem pode alterá-lo; aqui ele é descartado.
    async fn can_edit_tunnels(&self) -> Result<bool, CfError> {
        if let Some(tunnel) = self.tunnels().await?.first() {
            self.tunnel_token(&tunnel.id).await?;
        }
        Ok(true)
    }

    pub async fn tunnels(&self) -> Result<Vec<Tunnel>, CfError> {
        let path = ["accounts", &self.account, "cfd_tunnel"];
        let raw: Vec<RawTunnel> = self.list(Grant::Tunnels, &path, &[("is_deleted", "false")], 100).await?;
        Ok(raw.into_iter().map(Tunnel::from).collect())
    }

    pub async fn tunnel(&self, id: &str) -> Result<Tunnel, CfError> {
        let raw: RawTunnel = self.on_tunnel(Method::GET, id, None, None).await?;
        if raw.deleted_at.is_some() { Err(CfError::NotFound) } else { Ok(raw.into()) }
    }

    /// Cria um túnel com os endereços guardados no Cloudflare.
    pub async fn create_tunnel(&self, name: &Name) -> Result<Tunnel, CfError> {
        let path = ["accounts", &self.account, "cfd_tunnel"];
        let body = Some(json!({ "name": name, "config_src": "cloudflare" }));
        let raw: RawTunnel = self.send(Call { method: Method::POST, grant: Grant::Tunnels, path: &path, body }).await?;
        Ok(raw.into())
    }

    /// O Cloudflare recusa enquanto houver um `cloudflared` conectado.
    pub async fn delete_tunnel(&self, id: &str) -> Result<(), CfError> {
        self.on_tunnel::<Value>(Method::DELETE, id, None, None).await.map(drop)
    }

    /// Segredo usado pelo `cloudflared` para se conectar.
    pub async fn tunnel_token(&self, id: &str) -> Result<Secret, CfError> {
        self.on_tunnel::<String>(Method::GET, id, Some("token"), None).await.map(Secret::new)
    }

    pub async fn ingress(&self, tunnel: &str) -> Result<Ingress, CfError> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(default)]
            config: Value,
        }
        let raw: Raw = self.on_tunnel(Method::GET, tunnel, Some("configurations"), None).await?;
        Ingress::from_config(raw.config)
    }

    /// Substitui a configuração inteira do túnel. Parta sempre de [`Cloudflare::ingress`].
    pub async fn put_ingress(&self, tunnel: &str, ingress: &Ingress) -> Result<(), CfError> {
        let body = Some(json!({ "config": ingress.config() }));
        self.on_tunnel::<Value>(Method::PUT, tunnel, Some("configurations"), body).await.map(drop)
    }

    async fn on_tunnel<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        id: &str,
        resource: Option<&str>,
        body: Option<Value>,
    ) -> Result<T, CfError> {
        // Um `id` vazio ou com barras mudaria o alvo da chamada.
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
            return Err(CfError::Invalid("túnel"));
        }
        let mut path = vec!["accounts", &self.account, "cfd_tunnel", id];
        path.extend(resource);
        self.send(Call { method, grant: Grant::Tunnels, path: &path, body }).await
    }
}
