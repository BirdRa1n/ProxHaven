use futures_util::{SinkExt, StreamExt};
use pve_client::{
    ConsoleTarget, GuestKind, GuestRef, Login, PowerAction, PveClient, PveError, Secret, Ticket, Timeframe, Upid,
};
use pve_mock::{MockPve, PASSWORD};

const GIB: u64 = 1 << 30;

async fn connect(user: &str) -> (MockPve, PveClient, Ticket) {
    let mock = MockPve::start().await;
    let client = PveClient::new(mock.url(), mock.leaf_der()).unwrap();
    let Login::Done(ticket) = client.login(user, "pve", &Secret::new(PASSWORD)).await.unwrap() else {
        panic!("segundo fator inesperado");
    };
    (mock, client, ticket)
}

fn guest(kind: GuestKind, vmid: u32) -> GuestRef {
    GuestRef { node: "pve".into(), kind, vmid }
}

#[tokio::test]
async fn resources_are_typed() {
    let (_mock, client, ticket) = connect("admin").await;
    let (nodes, guests, storages) = client.resources(&ticket).await.unwrap();
    assert_eq!((nodes.len(), guests.len(), storages.len()), (1, 3, 2));
    assert_eq!((nodes[0].name.as_str(), nodes[0].threads, nodes[0].version.as_str()), ("pve", 8, "9.3.1"));
    assert!(nodes[0].online);
    let web = &guests[0];
    assert_eq!(web.id, guest(GuestKind::Lxc, 201));
    assert_eq!((web.name.as_str(), web.running, web.mem, web.mem_max), ("web-demo", true, GIB, 4 * GIB));
    assert_eq!((storages[0].name.as_str(), storages[0].used, storages[0].total), ("local", 30 * GIB, 100 * GIB));
    assert!(storages[0].active);
}

#[tokio::test]
async fn qemu_disk_usage_is_unknown() {
    let (_mock, client, ticket) = connect("admin").await;
    let (_, guests, _) = client.resources(&ticket).await.unwrap();
    let disk = |vmid| guests.iter().find(|g| g.id.vmid == vmid).unwrap().disk;
    assert_eq!(disk(201), Some(5 * GIB));
    assert_eq!(disk(202), None, "container desligado também não informa uso");
    assert_eq!(disk(301), None);
}

#[tokio::test]
async fn viewer_sees_only_allowed() {
    let (_mock, client, ticket) = connect("viewer").await;
    let (nodes, guests, storages) = client.resources(&ticket).await.unwrap();
    assert_eq!(guests.iter().map(|g| g.id.vmid).collect::<Vec<_>>(), [201]);
    assert_eq!((nodes.len(), nodes[0].mem_max, storages.len()), (1, 0, 0));
    let denied = client.guest_detail(&ticket, &guest(GuestKind::Lxc, 202)).await;
    assert!(matches!(denied, Err(PveError::Forbidden)), "{denied:?}");
}

#[tokio::test]
async fn detail_reads_address_and_storage() {
    let (mock, client, ticket) = connect("admin").await;
    let lxc = client.guest_detail(&ticket, &guest(GuestKind::Lxc, 201)).await.unwrap();
    assert_eq!(lxc.ip.as_deref(), Some("192.0.2.21"), "endereço da rede, não o do Docker");
    assert_eq!((lxc.storage.as_deref(), lxc.os.as_str(), lxc.onboot), (Some("dados"), "debian", true));
    mock.state().guests.get_mut(&301).unwrap().agent = true;
    let vm = client.guest_detail(&ticket, &guest(GuestKind::Qemu, 301)).await.unwrap();
    assert_eq!((vm.ip.as_deref(), vm.storage.as_deref()), (Some("192.0.2.31"), Some("local")));
}

#[tokio::test]
async fn stopped_guest_has_no_ip() {
    let (_mock, client, ticket) = connect("admin").await;
    let detail = client.guest_detail(&ticket, &guest(GuestKind::Lxc, 202)).await.unwrap();
    assert_eq!((detail.ip, detail.onboot), (None, false));
}

#[tokio::test]
async fn stopped_container_uses_its_fixed_address() {
    let (mock, client, ticket) = connect("admin").await;
    mock.state().guests.get_mut(&202).unwrap().fixed_ip = Some("192.0.2.22/24".into());
    let detail = client.guest_detail(&ticket, &guest(GuestKind::Lxc, 202)).await.unwrap();
    assert_eq!(detail.ip.as_deref(), Some("192.0.2.22"));
    mock.state().guests.get_mut(&202).unwrap().fixed_ip = Some("dhcp".into());
    assert_eq!(client.guest_detail(&ticket, &guest(GuestKind::Lxc, 202)).await.unwrap().ip, None);
}

#[tokio::test]
async fn vm_without_agent_has_no_ip() {
    let (_mock, client, ticket) = connect("admin").await;
    let detail = client.guest_detail(&ticket, &guest(GuestKind::Qemu, 301)).await.unwrap();
    assert_eq!(detail.ip, None);
}

#[tokio::test]
async fn missing_guest_is_not_found() {
    let (_mock, client, ticket) = connect("admin").await;
    let result = client.guest_detail(&ticket, &guest(GuestKind::Lxc, 999)).await;
    assert!(matches!(result, Err(PveError::NotFound)), "{result:?}");
}

#[tokio::test]
async fn history_keeps_gaps() {
    let (_mock, client, ticket) = connect("admin").await;
    let samples = client.guest_history(&ticket, &guest(GuestKind::Lxc, 201), Timeframe::Day).await.unwrap();
    assert_eq!(samples.len(), 288, "um dia em intervalos de cinco minutos");
    assert_eq!(samples[1].time - samples[0].time, 300);
    assert!((samples[0].cpu.unwrap() - 0.102).abs() < 1e-9, "média dos cinco minutos");
    assert_eq!((samples[140].cpu, samples[141].mem), (None, None));
    assert!(samples[142].cpu.is_some());
    let node = client.node_history(&ticket, "pve", Timeframe::Day).await.unwrap();
    assert!(node[0].mem.unwrap() >= GIB as f64 && node[0].net_in == Some(1000.5));
}

#[tokio::test]
async fn history_asks_for_the_chosen_period() {
    let (_mock, client, ticket) = connect("admin").await;
    let week = client.guest_history(&ticket, &guest(GuestKind::Lxc, 201), Timeframe::Week).await.unwrap();
    assert_eq!(week.len(), 288);
    assert_eq!(week[1].time - week[0].time, 5 * 7 * 60, "uma semana em 288 pontos");
    let month = client.node_history(&ticket, "pve", Timeframe::Month).await.unwrap();
    assert_eq!(month[1].time - month[0].time, 5 * 30 * 60);
}

#[tokio::test]
async fn shutdown_sends_csrf() {
    let (mock, client, ticket) = connect("admin").await;
    let target = guest(GuestKind::Lxc, 201);
    let forged = Ticket::from_parts(ticket.userid.clone(), ticket.secrets().0.clone(), Secret::new("outro"));
    let refused = client.power(&forged, &target, PowerAction::Shutdown).await;
    assert!(matches!(refused, Err(PveError::Unauthorized)), "{refused:?}");

    let task = client.power(&ticket, &target, PowerAction::Shutdown).await.unwrap();
    assert!(client.task_status(&ticket, &task).await.unwrap().running);
    let done = client.task_status(&ticket, &task).await.unwrap();
    assert_eq!((done.running, done.ok, done.message), (false, Some(true), None));
    assert!(!mock.state().guests[&201].running);
}

#[tokio::test]
async fn failed_task_keeps_the_message() {
    let (mock, client, ticket) = connect("admin").await;
    mock.state().task_error = Some("CT is locked (backup)".into());
    mock.state().task_polls = 0;
    let task = client.power(&ticket, &guest(GuestKind::Lxc, 201), PowerAction::Stop).await.unwrap();
    let status = client.task_status(&ticket, &task).await.unwrap();
    assert_eq!((status.ok, status.message.as_deref()), (Some(false), Some("CT is locked (backup)")));
}

#[tokio::test]
async fn tasks_are_listed_newest_first() {
    let (mock, client, ticket) = connect("admin").await;
    mock.state().task_polls = 0;
    mock.state().task_error = Some("CT is locked (backup)".into());
    let task = client.power(&ticket, &guest(GuestKind::Lxc, 201), PowerAction::Stop).await.unwrap();
    let tasks = client.node_tasks(&ticket, "pve", 30).await.unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0].id, task);
    assert_eq!(
        (tasks[0].running, tasks[0].ok, tasks[0].message.as_deref()),
        (false, Some(false), Some("CT is locked (backup)"))
    );
    let backup = &tasks[1];
    assert_eq!(
        (backup.kind.as_str(), backup.target.as_deref(), backup.user.as_str()),
        ("vzdump", Some("201"), "admin@pve")
    );
    assert_eq!((backup.running, backup.ok, backup.end.map(|end| end - backup.start)), (false, Some(true), Some(5)));
}

#[tokio::test]
async fn running_task_has_no_result() {
    let (_mock, client, ticket) = connect("admin").await;
    client.power(&ticket, &guest(GuestKind::Lxc, 201), PowerAction::Shutdown).await.unwrap();
    let tasks = client.node_tasks(&ticket, "pve", 30).await.unwrap();
    assert_eq!((tasks[0].running, tasks[0].ok, tasks[0].end), (true, None, None));
}

#[tokio::test]
async fn viewer_sees_only_own_tasks() {
    let (_mock, client, ticket) = connect("viewer").await;
    assert!(client.node_tasks(&ticket, "pve", 30).await.unwrap().is_empty());
}

#[tokio::test]
async fn task_log_is_read_in_parts() {
    let (_mock, client, ticket) = connect("admin").await;
    let backup = client.node_tasks(&ticket, "pve", 30).await.unwrap().remove(0).id;
    let log = client.task_log(&ticket, &backup, 0, 500).await.unwrap();
    assert_eq!((log.len(), log[0].n, log.last().unwrap().t.as_str()), (7, 1, "TASK OK"));
    let rest = client.task_log(&ticket, &backup, 5, 500).await.unwrap();
    assert_eq!(rest.iter().map(|l| l.n).collect::<Vec<_>>(), [6, 7]);
}

#[test]
fn upid_is_validated() {
    let upid: Upid = "UPID:pve:00000001:0000AAAA:67000000:vzstart:201:admin@pve:".parse().unwrap();
    assert_eq!(upid.node(), "pve");
    for bad in
        ["", "UPID", "UPID::1:2:3:a:1:u:", "UPID:../x:1:2:3:a:1:u:", "pve:1:2:3:a:1:u:", "UPID:pve:1/2:2:3:a:1:u:"]
    {
        assert!(bad.parse::<Upid>().is_err(), "{bad}");
    }
}

#[tokio::test]
async fn exact_permissions_for_a_path() {
    let (_mock, client, ticket) = connect("viewer").await;
    let permissions = client.permissions_at(&ticket, "/vms/202").await.unwrap();
    assert!(!permissions.has("/vms/202", "VM.Audit"));
    let permissions = client.permissions_at(&ticket, "/vms/201").await.unwrap();
    assert!(permissions.has("/vms/201", "VM.Audit"));
}

#[tokio::test]
async fn container_console_is_authenticated() {
    let (_mock, client, ticket) = connect("admin").await;
    let target = guest(GuestKind::Lxc, 201);
    let console = client.open_console(&ticket, &ConsoleTarget::Guest(target.clone())).await.unwrap();
    assert!(console.password.is_none() && !format!("{console:?}").contains("console+"));
    let mut socket = client.console_socket(&ticket, &ConsoleTarget::Guest(target.clone()), &console).await.unwrap();
    socket.stream.send("0:2:ls".into()).await.unwrap();
    assert_eq!(socket.stream.next().await.unwrap().unwrap().into_data().as_ref(), b"0:2:ls");
}

#[tokio::test]
async fn vm_console_has_temporary_password() {
    let (_mock, client, ticket) = connect("admin").await;
    let target = guest(GuestKind::Qemu, 301);
    let console = client.open_console(&ticket, &ConsoleTarget::Guest(target.clone())).await.unwrap();
    assert_eq!(console.password.as_ref().unwrap().expose(), "vnc-temp");
    let mut socket = client.console_socket(&ticket, &ConsoleTarget::Guest(target.clone()), &console).await.unwrap();
    socket.stream.send(vec![1, 2, 3].into()).await.unwrap();
    assert_eq!(socket.stream.next().await.unwrap().unwrap().into_data().as_ref(), [1, 2, 3]);
}
