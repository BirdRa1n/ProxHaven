use protocol::network::Grant;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CfError {
    /// Token recusado, ou sem esta permissão.
    #[error("o Cloudflare recusou o token ({0:?})")]
    Denied(Grant),
    #[error("não encontrado no Cloudflare")]
    NotFound,
    #[error("limite de chamadas do Cloudflare atingido")]
    Limited,
    #[error("o Cloudflare não respondeu")]
    Unreachable,
    /// Nada foi alterado: falta confirmar a troca do registro.
    #[error("o endereço já aponta para {to}")]
    DnsElsewhere { to: String },
    #[error("nenhum domínio desta conta corresponde ao endereço")]
    ZoneNotFound,
    /// A configuração deste túnel vem de um arquivo na máquina, não do Cloudflare.
    #[error("o túnel é configurado por um arquivo na máquina")]
    LocalConfig,
    #[error("valor inválido: {0}")]
    Invalid(&'static str),
    #[error("o Cloudflare respondeu com erro: {0}")]
    Api(String),
}
