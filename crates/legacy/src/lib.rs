//! Leitura do banco do WG Manager e relatório de migração

use serde::{Deserialize, Serialize};

/// Dados lidos do WG Manager. Nunca contém segredos, só se eles existem.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LegacyData {}
