//! Entrada em um container sem privilégios, com espaços de usuários e de montagem de verdade.
//! Exige root em Linux: `sudo -E cargo test -p tools --test guest -- --ignored`.
#![cfg(target_os = "linux")]

use std::fs::{self, Permissions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, chown};
use std::process::{Child, Command, Stdio};

use files::{FileCode, FileError, FileOp, FileReply};

/// Primeiro número de usuário de um container, como o Proxmox usa.
const BASE: u32 = 100_000;

/// Faz o papel do processo inicial do container: cria os espaços, espera o mapa de usuários e monta
/// um disco que só existe lá dentro.
const INIT: &str = r#"
import os, subprocess, sys, time
os.unshare(os.CLONE_NEWUSER | os.CLONE_NEWNS)
print("espera", flush=True)
sys.stdin.readline()
os.setresgid(0, 0, 0)
os.setresuid(0, 0, 0)
subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/mnt"], check=True)
open("/mnt/dentro", "w").write("do container")
print("pronto", flush=True)
time.sleep(60)
"#;

struct Guest(Child);

impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn guest() -> Guest {
    let mut child =
        Command::new("python3").args(["-c", INIT]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "espera");
    for map in ["uid_map", "gid_map"] {
        fs::write(format!("/proc/{}/{map}", child.id()), format!("0 {BASE} 65536")).unwrap();
    }
    child.stdin.as_mut().unwrap().write_all(b"\n").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "pronto");
    Guest(child)
}

fn worker(pid: u32, op: &FileOp, body: &[u8]) -> Result<Result<FileReply, FileError>, Option<i32>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_proxhaven-tools"))
        .args(["worker", "guest", &pid.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let header = serde_json::to_vec(op).unwrap();
    let mut stdin = child.stdin.take().unwrap();
    // Um processo que recusa a entrada fecha antes de ler tudo.
    let _ = stdin.write_all(&(header.len() as u32).to_be_bytes());
    let _ = stdin.write_all(&header);
    let _ = stdin.write_all(body);
    drop(stdin);
    let mut reply = Vec::new();
    child.stdout.take().unwrap().read_to_end(&mut reply).unwrap();
    let status = child.wait().unwrap();
    if status.success() { Ok(serde_json::from_slice(&reply[4..]).unwrap()) } else { Err(status.code()) }
}

#[test]
#[ignore = "exige root"]
fn a_guest_worker_has_only_the_rights_of_the_guest() {
    let guest = guest();
    let pid = guest.0.id();
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), Permissions::from_mode(0o755)).unwrap();
    let path = |name: &str| dir.path().join(name).to_str().unwrap().to_owned();

    // O disco montado lá dentro aparece; o servidor não o vê.
    let inside = worker(pid, &FileOp::Read { path: "/mnt/dentro".into() }, b"").unwrap().unwrap();
    assert!(matches!(&inside, FileReply::Text { text, .. } if text == "do container"), "{inside:?}");
    assert!(!fs::exists("/mnt/dentro").unwrap());

    // Arquivo do root do servidor: nem ler, nem trocar.
    fs::write(path("segredo"), "do servidor").unwrap();
    fs::set_permissions(path("segredo"), Permissions::from_mode(0o600)).unwrap();
    let refused = worker(pid, &FileOp::Read { path: path("segredo") }, b"").unwrap().unwrap_err();
    assert_eq!(refused.code, FileCode::Denied);
    let new = FileOp::Write { path: path("novo"), version: None };
    assert_eq!(worker(pid, &new, b"x").unwrap().unwrap_err().code, FileCode::Denied);

    // Na pasta que é do container, o arquivo novo nasce com o dono dele.
    fs::create_dir(path("dele")).unwrap();
    chown(path("dele"), Some(BASE), Some(BASE)).unwrap();
    let new = FileOp::Write { path: path("dele/novo"), version: None };
    assert!(matches!(worker(pid, &new, b"oi").unwrap(), Ok(FileReply::Saved { .. })));
    let made = fs::metadata(path("dele/novo")).unwrap();
    assert_eq!((made.uid(), made.gid(), fs::read(path("dele/novo")).unwrap()), (BASE, BASE, b"oi".to_vec()));

    // E a lixeira fica onde o container pode escrever.
    let gone = worker(pid, &FileOp::Trash { path: path("dele/novo") }, b"").unwrap();
    assert_eq!(gone, Ok(FileReply::Done));
    assert!(fs::exists(path("dele/.proxhaven-trash")).unwrap());
}

#[test]
#[ignore = "exige root"]
fn a_process_with_the_rights_of_the_server_is_refused() {
    let refused = worker(std::process::id(), &FileOp::List { path: "/".into() }, b"");
    assert_eq!(refused, Err(Some(files::worker::PRIVILEGED)));
}
