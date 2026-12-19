use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;

use crate::{ApiError, AppState};

/// Endereço de quem está usando o painel.
///
/// O cabeçalho só vale quando a conexão vem de um proxy da configuração. De qualquer outro lugar,
/// seria o próprio visitante escolhendo o endereço que aparece no registro.
pub struct ClientIp(pub IpAddr);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let ConnectInfo(peer) = parts.extensions.get::<ConnectInfo<SocketAddr>>().copied().ok_or(ApiError::INTERNAL)?;
        let (peer, config) = (peer.ip().to_canonical(), state.config());
        let trusted = config.trusted_proxies.iter().any(|proxy| proxy.to_canonical() == peer);
        let header = config.client_ip_header.as_ref().filter(|_| trusted);
        // Com vários endereços, o último é o que o proxy viu; os anteriores vêm do visitante.
        let sent = header.and_then(|name| parts.headers.get_all(name).iter().next_back());
        let told = sent.and_then(|v| v.to_str().ok()?.rsplit(',').next()?.trim().parse::<IpAddr>().ok());
        Ok(Self(told.map_or(peer, |ip| ip.to_canonical())))
    }
}
