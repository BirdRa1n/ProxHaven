//! Contas, túneis e endereços públicos do Cloudflare. Um túnel muda de cada vez, pela fila da área de rede.

use cloudflare::{CfError, Cloudflare};
use network::{Hostname, Name};
use protocol::network::{NetErrorCode, RouteInput, SecretText, Service, TunnelPlace, TunnelState, TunnelView};
use pve_client::Secret;

use super::{Net, Outcome, Refusal};
use crate::store::{Account, AccountSeen, Route, SecretOf, Stored, Tunnel, TunnelSeen};

impl From<CfError> for Refusal {
    fn from(error: CfError) -> Self {
        match error {
            CfError::Denied(grant) => Self::with(NetErrorCode::CloudflareDenied, format!("{grant:?}").to_lowercase()),
            CfError::Unreachable | CfError::Limited => Self::new(NetErrorCode::CloudflareUnreachable),
            CfError::DnsElsewhere { to } => Self::with(NetErrorCode::DnsElsewhere, to),
            CfError::NotFound => Self::with(NetErrorCode::NotFound, "cloudflare"),
            CfError::ZoneNotFound => Self::with(NetErrorCode::CloudflareFailed, "zone"),
            CfError::LocalConfig => Self::with(NetErrorCode::CloudflareFailed, "local_config"),
            CfError::Invalid(what) => Self::with(NetErrorCode::CloudflareFailed, what),
            CfError::Api(_) => Self::new(NetErrorCode::CloudflareFailed),
        }
    }
}

pub(super) fn service_text(s: &Service) -> String {
    format!("{:?}://{}:{}", s.scheme, s.host, s.port).to_lowercase()
}

/// O túnel mudou e o DNS talvez não: a recusa diz o que faltou.
fn dns_result(error: Option<CfError>, missing: &str) -> Outcome<()> {
    match error {
        None => Ok(()),
        Some(CfError::Denied(_)) => Err(Refusal::with(NetErrorCode::CloudflareDenied, missing)),
        Some(error) => Err(Refusal { detail: Some(missing.into()), ..Refusal::from(error) }),
    }
}

impl Net {
    pub(super) fn cloudflare_for(&self, account: &Stored<Account>) -> Outcome<Cloudflare> {
        let token = self
            .store
            .read(|v| v.secret(SecretOf::AccountToken(account.id)))?
            .ok_or(Refusal::new(NetErrorCode::CloudflareDenied))?;
        Ok(Cloudflare::new(self.cf_base.clone(), &account.config.account, token)?)
    }

    fn account(&self, id: i64) -> Outcome<Stored<Account>> {
        self.store.read(|v| v.get::<Account>(id))?.ok_or(Refusal::new(NetErrorCode::NotFound))
    }

    fn tunnel(&self, id: i64) -> Outcome<(Stored<Tunnel>, Stored<Account>)> {
        let tunnel = self.store.read(|v| v.get::<Tunnel>(id))?.ok_or(Refusal::new(NetErrorCode::NotFound))?;
        let account = self.account(tunnel.config.account)?;
        Ok((tunnel, account))
    }

    pub(super) async fn add_account(
        &self,
        expected: u64,
        name: Name,
        account: String,
        token: SecretText,
    ) -> Outcome<()> {
        let token = Secret::new(token.0);
        let client = Cloudflare::new(self.cf_base.clone(), &account, token.clone())?;
        let missing = client.missing_grants().await?;
        // Sem acesso aos túneis a conta não serve para nada aqui: quase sempre é token errado.
        if missing.contains(&protocol::network::Grant::Tunnels) {
            return Err(Refusal::with(NetErrorCode::CloudflareDenied, "tunnels"));
        }
        let config = Account { name, account };
        let id = self.store.change(expected, |tx| {
            let id = tx.add(None, &config)?;
            tx.set_secret(SecretOf::AccountToken(id), &token)?;
            Ok(id)
        })?;
        self.store.saw::<Account>(id, &AccountSeen { missing: Some(missing), others: Vec::new() })?;
        if let Ok(account) = self.account(id) {
            self.refresh_account(&account).await;
        }
        Ok(())
    }

    pub(super) fn remove_account(&self, expected: u64, id: i64) -> Outcome<()> {
        self.account(id)?;
        if self.store.read(|v| v.list::<Tunnel>())?.iter().any(|t| t.config.account == id) {
            return Err(Refusal::with(NetErrorCode::TunnelInUse, "tunnels"));
        }
        self.store.change(expected, |tx| tx.remove::<Account>(id))?;
        Ok(())
    }

    pub(super) async fn create_tunnel(
        &self,
        expected: u64,
        account: i64,
        name: Name,
        vmid: Option<u32>,
    ) -> Outcome<()> {
        let account = self.account(account)?;
        let client = self.cloudflare_for(&account)?;
        let created = client.create_tunnel(&name).await?;
        let token = client.tunnel_token(&created.id).await?;
        let place = vmid.map_or(TunnelPlace::Host, |vmid| TunnelPlace::Guest { vmid });
        let config = Tunnel { account: account.id, tunnel: created.id, name: created.name, place };
        let id = self.store.change(expected, |tx| {
            let id = tx.add(None, &config)?;
            tx.set_secret(SecretOf::TunnelToken(id), &token)?;
            Ok(id)
        })?;
        self.store.saw::<Tunnel>(id, &TunnelSeen { state: created.state, routes: Vec::new() })?;
        Ok(())
    }

    pub(super) async fn adopt_tunnel(
        &self,
        expected: u64,
        account: i64,
        tunnel: String,
        place: TunnelPlace,
    ) -> Outcome<()> {
        let account = self.account(account)?;
        if self.store.read(|v| v.list::<Tunnel>())?.iter().any(|t| t.config.tunnel == tunnel) {
            return Err(Refusal::with(NetErrorCode::Failed, "already_adopted"));
        }
        let client = self.cloudflare_for(&account)?;
        let found = client.tunnel(&tunnel).await?;
        let token = client.tunnel_token(&found.id).await?;
        let config = Tunnel { account: account.id, tunnel: found.id, name: found.name, place };
        let id = self.store.change(expected, |tx| {
            let id = tx.add(None, &config)?;
            tx.set_secret(SecretOf::TunnelToken(id), &token)?;
            Ok(id)
        })?;
        self.store.saw::<Tunnel>(id, &TunnelSeen { state: found.state, routes: Vec::new() })?;
        self.refresh_account(&account).await;
        Ok(())
    }

    /// Só apaga um túnel parado e sem endereços: os visitantes nunca caem num túnel que some.
    pub(super) async fn remove_tunnel(&self, expected: u64, id: i64) -> Outcome<()> {
        let (tunnel, account) = self.tunnel(id)?;
        let client = self.cloudflare_for(&account)?;
        let found = client.tunnel(&tunnel.config.tunnel).await?;
        if matches!(found.state, TunnelState::Healthy | TunnelState::Degraded) {
            return Err(Refusal::with(NetErrorCode::TunnelInUse, "running"));
        }
        let routes = client.route_views(&tunnel.config.tunnel, &[]).await.unwrap_or_default();
        let ours = self.store.read(|v| v.list::<Route>())?.iter().any(|r| r.config.tunnel == id);
        if ours || !routes.is_empty() {
            return Err(Refusal::with(NetErrorCode::TunnelInUse, "routes"));
        }
        client.delete_tunnel(&tunnel.config.tunnel).await?;
        self.store.change(expected, |tx| tx.remove::<Tunnel>(id))?;
        Ok(())
    }

    pub(super) async fn save_route(&self, expected: u64, input: RouteInput) -> Outcome<()> {
        let (tunnel, account) = self.tunnel(input.tunnel)?;
        let client = self.cloudflare_for(&account)?;
        let change = client.save_route(&tunnel.config.tunnel, &input.host, &input.service, input.replace_dns).await?;
        let routes = self.store.read(|v| v.list::<Route>())?;
        let existing = routes.iter().find(|r| r.config.tunnel == tunnel.id && r.config.host == input.host.as_str());
        let config = Route { tunnel: tunnel.id, host: input.host.to_string(), service: service_text(&input.service) };
        self.store.change(expected, |tx| match existing {
            Some(r) => tx.update(r.id, &config),
            None => tx.add(None, &config).map(|_| ()),
        })?;
        self.refresh_tunnel(&client, &tunnel).await;
        // O túnel já mudou; o DNS não. Repetir é seguro e só tenta o que falta.
        dns_result(change.dns_error, "dns")
    }

    pub(super) async fn remove_route(&self, expected: u64, id: i64, host: Hostname) -> Outcome<()> {
        let (tunnel, account) = self.tunnel(id)?;
        let client = self.cloudflare_for(&account)?;
        let change = client.remove_route(&tunnel.config.tunnel, &host).await?;
        let routes = self.store.read(|v| v.list::<Route>())?;
        let existing = routes.iter().find(|r| r.config.tunnel == id && r.config.host == host.as_str()).map(|r| r.id);
        self.store.change(expected, |tx| match existing {
            Some(route) => tx.remove::<Route>(route),
            None => Ok(()),
        })?;
        self.refresh_tunnel(&client, &tunnel).await;
        // O endereço já saiu do túnel, mas o registro pode ter ficado. Repetir só tenta o que falta.
        dns_result(change.dns_error, "dns_left")
    }

    async fn refresh_tunnel(&self, client: &Cloudflare, tunnel: &Stored<Tunnel>) {
        let routes = self.store.read(|v| v.list::<Route>()).unwrap_or_default();
        let known: Vec<Hostname> = routes
            .iter()
            .filter(|r| r.config.tunnel == tunnel.id)
            .filter_map(|r| Hostname::try_from(r.config.host.clone()).ok())
            .collect();
        let state = client.tunnel(&tunnel.config.tunnel).await.map_or(tunnel.seen.state, |t| t.state);
        let routes =
            client.route_views(&tunnel.config.tunnel, &known).await.unwrap_or_else(|_| tunnel.seen.routes.clone());
        let _ = self.store.saw::<Tunnel>(tunnel.id, &TunnelSeen { state, routes });
    }

    pub(super) async fn refresh_account(&self, account: &Stored<Account>) {
        let Ok(client) = self.cloudflare_for(account) else { return };
        let adopted = self.store.read(|v| v.list::<Tunnel>()).unwrap_or_default();
        let missing = client.missing_grants().await.ok().or_else(|| account.seen.missing.clone());
        let others = match client.tunnels().await {
            Ok(list) => list
                .into_iter()
                .filter(|t| !adopted.iter().any(|a| a.config.tunnel == t.id))
                .map(|t| TunnelView {
                    id: None,
                    account: account.id,
                    tunnel: t.id,
                    name: t.name,
                    place: TunnelPlace::Unknown,
                    state: t.state,
                    routes: Vec::new(),
                })
                .collect(),
            Err(_) => account.seen.others.clone(),
        };
        let _ = self.store.saw::<Account>(account.id, &AccountSeen { missing, others });
        for tunnel in adopted.iter().filter(|t| t.config.account == account.id) {
            self.refresh_tunnel(&client, tunnel).await;
        }
    }

    pub(super) async fn refresh_cloudflare(&self) {
        for account in self.store.read(|v| v.list::<Account>()).unwrap_or_default() {
            self.refresh_account(&account).await;
        }
    }
}
