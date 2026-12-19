use std::fs;
use std::io::{Cursor, Read};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::PathBuf;

use files::{FileCode, FileOp, FileReply, Kind, MAX_TEXT, Rules, TrashEntry, run};
use tempfile::TempDir;

struct Fx {
    _dir: TempDir,
    root: PathBuf,
    rules: Rules,
}

fn fx() -> Fx {
    let dir = tempfile::tempdir().unwrap();
    // No macOS a pasta temporária passa por um atalho.
    let root = dir.path().canonicalize().unwrap();
    for name in ["secret", "fixed", "work"] {
        fs::create_dir(root.join(name)).unwrap();
    }
    fs::write(root.join("secret/key"), "chave").unwrap();
    fs::write(root.join("fixed/conf"), "fixo").unwrap();
    let rules =
        Rules { hidden: vec![root.join("secret")], read_only: vec![root.join("fixed")], ceiling: Some(root.clone()) };
    Fx { _dir: dir, root, rules }
}

impl Fx {
    fn p(&self, path: &str) -> String {
        self.root.join(path).to_str().unwrap().to_owned()
    }

    fn body(&self, op: FileOp, body: &[u8]) -> Result<FileReply, FileCode> {
        run(op, &self.rules, &mut Cursor::new(body)).map(|(reply, _)| reply).map_err(|e| e.code)
    }

    fn run(&self, op: FileOp) -> Result<FileReply, FileCode> {
        self.body(op, b"")
    }

    fn open(&self, path: &str) -> (String, String) {
        match self.run(FileOp::Read { path: self.p(path) }).unwrap() {
            FileReply::Text { text, version, .. } => (text, version),
            other => panic!("{other:?}"),
        }
    }

    fn save(&self, path: &str, version: Option<&str>, text: &str) -> Result<FileReply, FileCode> {
        self.body(FileOp::Write { path: self.p(path), version: version.map(Into::into) }, text.as_bytes())
    }

    fn trash(&self) -> Vec<TrashEntry> {
        match self.run(FileOp::TrashList { path: self.p("work") }).unwrap() {
            FileReply::Trash { entries } => entries,
            other => panic!("{other:?}"),
        }
    }

    fn send(&self, offset: u64, size: u64, replace: bool, part: &[u8]) -> Result<FileReply, FileCode> {
        let op = FileOp::Upload {
            dir: self.p("work"),
            name: "big.bin".into(),
            upload: "0123456789abcdef0123456789abcdef".into(),
            offset,
            size,
            replace,
        };
        self.body(op, part)
    }
}

#[test]
fn lists_folders_first_and_hides_secrets() {
    let fx = fx();
    fs::write(fx.root.join("Beta.txt"), "12345").unwrap();
    fs::write(fx.root.join("alfa.txt"), "").unwrap();
    symlink("work", fx.root.join("atalho")).unwrap();
    let FileReply::Folder { entries, read_only, total, truncated, .. } =
        fx.run(FileOp::List { path: fx.p("") }).unwrap()
    else {
        panic!()
    };
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["atalho", "fixed", "work", "alfa.txt", "Beta.txt"], "a pasta secreta não aparece");
    assert_eq!((entries[0].kind, entries[0].target.as_deref()), (Kind::Link, Some("work")));
    assert_eq!(entries[4].size, 5);
    assert!(!read_only && !truncated && total > 0);
}

#[test]
fn refuses_paths_that_are_not_plain() {
    let fx = fx();
    for path in ["relative", "", "/a/../etc", "/a\0b"] {
        assert_eq!(fx.run(FileOp::List { path: path.into() }), Err(FileCode::InvalidPath), "{path:?}");
    }
    for name in ["", ".", "..", "a/b"] {
        let op = FileOp::Upload {
            dir: fx.p("work"),
            name: name.into(),
            upload: "0".repeat(32),
            offset: 0,
            size: 1,
            replace: false,
        };
        assert_eq!(fx.body(op, b"x"), Err(FileCode::InvalidPath), "{name:?}");
    }
    let op = FileOp::CancelUpload { dir: fx.p("work"), upload: "../../secret/key".into() };
    assert_eq!(fx.run(op), Err(FileCode::InvalidPath));
}

#[test]
fn links_do_not_get_around_the_rules() {
    let fx = fx();
    symlink(fx.root.join("secret"), fx.root.join("work/door")).unwrap();
    symlink(fx.root.join("fixed/conf"), fx.root.join("work/conf")).unwrap();
    assert_eq!(fx.run(FileOp::Read { path: fx.p("work/door/key") }), Err(FileCode::Denied));
    assert_eq!(fx.run(FileOp::List { path: fx.p("work/door") }), Err(FileCode::Denied));
    assert_eq!(fx.save("work/door/new", None, "x"), Err(FileCode::Denied));
    let (_, version) = fx.open("work/conf");
    assert_eq!(fx.save("work/conf", Some(&version), "x"), Err(FileCode::ReadOnly));
    assert_eq!(fx.run(FileOp::Permissions { path: fx.p("work/conf"), mode: 0o777 }), Err(FileCode::ReadOnly));
}

#[test]
fn a_folder_holding_a_protected_one_cannot_be_moved_or_deleted() {
    let fx = fx();
    let root = fx.p("");
    let root = root.trim_end_matches('/');
    assert_eq!(fx.run(FileOp::Trash { path: root.into() }), Err(FileCode::ReadOnly));
    assert_eq!(fx.run(FileOp::Move { from: root.into(), to: format!("{root}2") }), Err(FileCode::ReadOnly));
}

#[test]
fn opens_only_text() {
    let fx = fx();
    fs::write(fx.root.join("work/bin"), b"a\0b").unwrap();
    fs::write(fx.root.join("work/latin"), b"caf\xe9").unwrap();
    fs::write(fx.root.join("work/big"), vec![b'a'; MAX_TEXT as usize + 1]).unwrap();
    let read = |name: &str| fx.run(FileOp::Read { path: fx.p(name) }).unwrap_err();
    assert_eq!(read("work/bin"), FileCode::Binary);
    assert_eq!(read("work/latin"), FileCode::Binary);
    assert_eq!(read("work/big"), FileCode::TooLarge);
    assert_eq!(read("work"), FileCode::IsFolder);
    assert_eq!(read("work/none"), FileCode::NotFound);
    let _socket = std::os::unix::net::UnixListener::bind(fx.root.join("work/s")).unwrap();
    assert_eq!(read("work/s"), FileCode::Special);
}

#[test]
fn creates_a_file_and_never_over_another() {
    let fx = fx();
    assert!(matches!(fx.save("work/new.txt", None, "olá"), Ok(FileReply::Saved { .. })));
    assert_eq!(fs::read_to_string(fx.root.join("work/new.txt")).unwrap(), "olá");
    assert_eq!(fs::metadata(fx.root.join("work/new.txt")).unwrap().mode() & 0o777, 0o644);
    assert_eq!(fx.save("work/new.txt", None, "outro"), Err(FileCode::Exists));
    let left: Vec<_> = fs::read_dir(fx.root.join("work")).unwrap().collect();
    assert_eq!(left.len(), 1, "sobrou arquivo incompleto");
}

#[test]
fn a_stale_version_is_not_saved() {
    let fx = fx();
    fs::write(fx.root.join("work/a"), "um").unwrap();
    let (_, version) = fx.open("work/a");
    fs::write(fx.root.join("work/a"), "mudou por fora").unwrap();
    assert_eq!(fx.save("work/a", Some(&version), "dois"), Err(FileCode::Changed));
    assert_eq!(fx.open("work/a").0, "mudou por fora");
}

#[test]
fn saving_keeps_mode_and_the_previous_version() {
    let fx = fx();
    let path = fx.root.join("work/script");
    fs::write(&path, "v0").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
    for n in 1..=12 {
        let (_, version) = fx.open("work/script");
        fx.save("work/script", Some(&version), &format!("v{n}")).unwrap();
    }
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o750);
    let kept: Vec<_> = fx.trash().into_iter().filter(|e| e.previous).collect();
    assert_eq!(kept.len(), 10, "guarda as dez versões mais novas");
    fs::remove_file(&path).unwrap();
    fx.run(FileOp::Restore { path: fx.p("work"), id: kept[0].id.clone() }).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "v11");
}

#[test]
fn trash_returns_things_to_their_place() {
    let fx = fx();
    fs::create_dir(fx.root.join("work/dir")).unwrap();
    fs::write(fx.root.join("work/dir/a"), "a").unwrap();
    fx.run(FileOp::Trash { path: fx.p("work/dir") }).unwrap();
    assert!(!fx.root.join("work/dir").exists());
    let item = fx.trash().into_iter().find(|e| e.path.ends_with("/dir")).unwrap();
    assert!(item.kind == Kind::Folder && !item.previous);
    fs::create_dir(fx.root.join("work/dir")).unwrap();
    let restore = || fx.run(FileOp::Restore { path: fx.p("work"), id: item.id.clone() });
    assert_eq!(restore(), Err(FileCode::Exists), "não passa por cima");
    fs::remove_dir(fx.root.join("work/dir")).unwrap();
    restore().unwrap();
    assert_eq!(fs::read_to_string(fx.root.join("work/dir/a")).unwrap(), "a");
    for id in ["..", "", "a/b"] {
        assert_eq!(fx.run(FileOp::Purge { path: fx.p("work"), id: Some(id.into()) }), Err(FileCode::InvalidPath));
    }
}

#[test]
fn deleting_a_link_leaves_its_target() {
    let fx = fx();
    fs::write(fx.root.join("work/real"), "x").unwrap();
    symlink("real", fx.root.join("work/link")).unwrap();
    fx.run(FileOp::Trash { path: fx.p("work/link") }).unwrap();
    assert!(fx.root.join("work/real").exists() && !fx.root.join("work/link").is_symlink());
}

#[test]
fn moves_without_overwriting() {
    let fx = fx();
    fs::write(fx.root.join("work/a"), "a").unwrap();
    fs::write(fx.root.join("work/b"), "b").unwrap();
    let mv = |from: &str, to: &str| fx.run(FileOp::Move { from: fx.p(from), to: fx.p(to) });
    assert_eq!(mv("work/a", "work/b"), Err(FileCode::Exists));
    assert_eq!(mv("work/a", "fixed/a"), Err(FileCode::ReadOnly));
    assert_eq!(mv("work/a", "none/a"), Err(FileCode::NotFound));
    assert_eq!(mv("work/a", "work/c"), Ok(FileReply::Done));
    assert_eq!(fs::read_to_string(fx.root.join("work/c")).unwrap(), "a");
}

#[test]
fn uploads_in_parts() {
    let fx = fx();
    let target = fx.root.join("work/big.bin");
    assert_eq!(fx.send(0, 10, false, b"01234"), Ok(FileReply::Uploaded { received: 5, done: false }));
    assert!(!target.exists(), "incompleto não aparece com o nome final");
    assert_eq!(fx.send(8, 10, false, b"89"), Err(FileCode::Changed), "pulou um pedaço");
    assert_eq!(fx.send(5, 10, false, b"567"), Ok(FileReply::Uploaded { received: 8, done: false }));
    assert_eq!(fx.send(5, 10, false, b"56789"), Ok(FileReply::Uploaded { received: 10, done: true }), "parte repetida");
    assert_eq!(fs::read(&target).unwrap(), b"0123456789");
    assert_eq!(fx.send(0, 1, false, b"x"), Err(FileCode::Exists));
    let op = FileOp::List { path: fx.p("work") };
    let FileReply::Folder { entries, .. } = fx.run(op).unwrap() else { panic!() };
    assert_eq!(entries.len(), 1);
}

#[test]
fn an_upload_cannot_grow_past_its_size() {
    let fx = fx();
    assert_eq!(fx.send(0, 3, false, b"mais que tres"), Err(FileCode::TooLarge));
    assert_eq!(fx.send(0, u64::MAX / 2, false, b"x"), Err(FileCode::NoSpace));
    assert_eq!(fs::read_dir(fx.root.join("work")).unwrap().count(), 0);
}

#[test]
fn an_empty_file_can_be_sent() {
    let fx = fx();
    assert_eq!(fx.send(0, 0, false, b""), Ok(FileReply::Uploaded { received: 0, done: true }));
    assert_eq!(fs::metadata(fx.root.join("work/big.bin")).unwrap().len(), 0);
}

#[test]
fn downloads_the_content() {
    let fx = fx();
    fs::write(fx.root.join("work/a.txt"), "conteúdo").unwrap();
    let op = FileOp::Download { path: fx.p("work/a.txt") };
    let (reply, file) = run(op, &fx.rules, &mut std::io::empty()).unwrap();
    assert_eq!(reply, FileReply::Content { name: "a.txt".into(), size: 9 });
    let mut text = String::new();
    file.unwrap().read_to_string(&mut text).unwrap();
    assert_eq!(text, "conteúdo");
}

#[test]
fn the_worker_answers_with_a_frame_and_the_content() {
    let fx = fx();
    fs::write(fx.root.join("work/a"), "abc").unwrap();
    let op = serde_json::to_vec(&FileOp::Download { path: fx.p("work/a") }).unwrap();
    let mut input = (op.len() as u32).to_be_bytes().to_vec();
    input.extend(op);
    let mut output = Vec::new();
    files::worker::serve(&fx.rules, &mut input.as_slice(), &mut output).unwrap();
    let size = u32::from_be_bytes(output[..4].try_into().unwrap()) as usize;
    let reply: Result<FileReply, files::FileError> = serde_json::from_slice(&output[4..4 + size]).unwrap();
    assert_eq!(reply, Ok(FileReply::Content { name: "a".into(), size: 3 }));
    assert_eq!(&output[4 + size..], b"abc");
    assert!(files::worker::serve(&fx.rules, &mut [0xff; 8].as_slice(), &mut Vec::new()).is_err(), "quadro enorme");
}

#[test]
fn a_trash_planted_by_someone_else_is_not_used() {
    let fx = fx();
    fs::write(fx.root.join("work/a"), "a").unwrap();
    symlink("work", fx.root.join(".proxhaven-trash")).unwrap();
    assert_eq!(fx.run(FileOp::Trash { path: fx.p("work/a") }), Err(FileCode::Denied));
    fs::remove_file(fx.root.join(".proxhaven-trash")).unwrap();
    fs::create_dir(fx.root.join(".proxhaven-trash")).unwrap();
    fs::set_permissions(fx.root.join(".proxhaven-trash"), fs::Permissions::from_mode(0o777)).unwrap();
    assert_eq!(fx.run(FileOp::Trash { path: fx.p("work/a") }), Err(FileCode::Denied));
    assert!(fx.root.join("work/a").exists());
}

/// Disco de fora montado num container: a raiz pertence a outro, mas a pasta é de quem usa.
#[test]
fn trash_stays_where_it_can_be_written() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let fx = fx();
    fs::create_dir_all(fx.root.join("work/outside/mine")).unwrap();
    fs::write(fx.root.join("work/outside/mine/a"), "oi").unwrap();
    let outside = fx.root.join("work/outside");
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o555)).unwrap();
    let gone = fx.run(FileOp::Trash { path: fx.p("work/outside/mine/a") });
    let listed = fx.run(FileOp::TrashList { path: fx.p("work/outside/mine") });
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(gone, Ok(FileReply::Done));
    assert!(matches!(listed, Ok(FileReply::Trash { entries }) if entries.len() == 1));
    assert!(fx.trash().is_empty(), "fica abaixo da pasta que não é de quem usa");
}
