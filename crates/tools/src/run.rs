//! Programas do sistema, sempre sem shell do lado do servidor, com prazo e com limite de saída.

use std::io;
use std::process::Stdio;
use std::time::Duration;

use protocol::tools::ToolCode;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

use crate::{Config, Refusal};

/// A saída vem de dentro de um container, que pode mandar o quanto quiser.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;

#[derive(Debug)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Última linha com texto, que é onde os programas dizem o que houve.
    pub fn last_line(&self) -> String {
        let last = |text: &str| text.lines().rev().map(clean).find(|l| !l.is_empty());
        last(&self.stderr).or_else(|| last(&self.stdout)).unwrap_or_default().chars().take(300).collect()
    }
}

/// Tira sequências de terminal e outros caracteres de controle.
pub fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' if chars.peek() == Some(&'[') => {
                chars.next();
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim_end().to_owned()
}

pub fn command(config: &Config, program: &str) -> Command {
    let mut command = Command::new(program);
    command.env_clear().env("PATH", &config.path).env("LC_ALL", "C.UTF-8").stdin(Stdio::null()).kill_on_drop(true);
    command
}

async fn limited(reader: Option<impl AsyncRead + Unpin>) -> io::Result<String> {
    let mut bytes = Vec::new();
    if let Some(mut reader) = reader {
        (&mut reader).take(MAX_OUTPUT).read_to_end(&mut bytes).await?;
        // O resto é lido e jogado fora, para o programa não travar com a saída cheia.
        tokio::io::copy(&mut reader, &mut tokio::io::sink()).await?;
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub async fn run(config: &Config, program: &str, args: &[&str], limit: Duration) -> Result<Output, Refusal> {
    let work = async {
        let mut child = command(config, program).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        let (stdout, stderr) = tokio::try_join!(limited(child.stdout.take()), limited(child.stderr.take()))?;
        io::Result::Ok(Output { code: child.wait().await?.code(), stdout, stderr })
    };
    match timeout(limit, work).await {
        Ok(Ok(output)) => Ok(output),
        Ok(Err(error)) => {
            tracing::error!(program, %error, "não foi possível executar");
            Err(ToolCode::Internal.into())
        }
        Err(_) => {
            tracing::warn!(program, "passou do prazo");
            Err(Refusal::with(ToolCode::Internal, "timeout"))
        }
    }
}
