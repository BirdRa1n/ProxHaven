use pve_client::{Login, PveClient, PveError, Secret, Ticket};
use pve_mock::{MockPve, PASSWORD, TOTP};

async fn connect() -> (MockPve, PveClient) {
    let mock = MockPve::start().await;
    let client = PveClient::new(mock.url(), mock.leaf_der()).unwrap();
    (mock, client)
}

async fn login(client: &PveClient, user: &str) -> Ticket {
    match client.login(user, "pve", &Secret::new(PASSWORD)).await.unwrap() {
        Login::Done(ticket) => ticket,
        Login::NeedsTfa(_) => panic!("segundo fator inesperado"),
    }
}

#[tokio::test]
async fn login_returns_ticket() {
    let (_mock, client) = connect().await;
    assert_eq!(login(&client, "admin").await.userid, "admin@pve");
}

#[tokio::test]
async fn wrong_password_is_unauthorized() {
    let (_mock, client) = connect().await;
    let result = client.login("admin", "pve", &Secret::new("errada")).await;
    assert!(matches!(result, Err(PveError::Unauthorized)), "{result:?}");
}

#[tokio::test]
async fn totp_flow() {
    let (_mock, client) = connect().await;
    let Login::NeedsTfa(pending) = client.login("totp", "pve", &Secret::new(PASSWORD)).await.unwrap() else {
        panic!("deveria pedir o segundo fator");
    };
    let wrong = client.login_totp(&pending, "000000").await;
    assert!(matches!(wrong, Err(PveError::Unauthorized)), "{wrong:?}");
    assert_eq!(client.login_totp(&pending, TOTP).await.unwrap().userid, "totp@pve");
}

#[tokio::test]
async fn rejects_other_certificate() {
    let mock = MockPve::start().await;
    let other = pve_mock::self_signed().cert.der().to_vec();
    let client = PveClient::new(mock.url(), other).unwrap();
    let result = client.login("admin", "pve", &Secret::new(PASSWORD)).await;
    assert!(matches!(result, Err(PveError::CertificateMismatch)), "{result:?}");
    assert!(mock.calls().is_empty());
}

#[tokio::test]
async fn unreachable_server_is_reported() {
    let (mock, client) = connect().await;
    mock.stop();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let result = client.realms().await;
    assert!(matches!(result, Err(PveError::Unreachable)), "{result:?}");
}

#[tokio::test]
async fn restarting_server_is_unreachable() {
    let (mock, client) = connect().await;
    mock.state().offline = true;
    let result = client.realms().await;
    assert!(matches!(result, Err(PveError::Unreachable)), "{result:?}");
}

#[tokio::test]
async fn debug_hides_secrets() {
    let (_mock, client) = connect().await;
    let ticket = login(&client, "admin").await;
    let shown = format!("{ticket:?} {:?}", Secret::new(PASSWORD));
    assert!(shown.contains("***"));
    assert!(!shown.contains("segredo") && !shown.contains("CSRF:") && !shown.contains(PASSWORD));
}

#[tokio::test]
async fn renew_returns_new_ticket() {
    let (_mock, client) = connect().await;
    let old = login(&client, "admin").await;
    let new = client.renew(&old).await.unwrap();
    assert_eq!(new.userid, "admin@pve");
    assert_ne!(new.secrets().0.expose(), old.secrets().0.expose());
}

#[tokio::test]
async fn viewer_permissions() {
    let (_mock, client) = connect().await;
    let viewer = login(&client, "viewer").await;
    let permissions = client.permissions(&viewer).await.unwrap();
    assert!(permissions.has("/vms/201", "VM.Audit"));
    assert!(!permissions.has("/vms/202", "VM.Audit"));
    assert!(!permissions.has("/", "Sys.Modify"));
}

#[tokio::test]
async fn permissions_follow_parent_paths() {
    let (_mock, client) = connect().await;
    let admin = login(&client, "admin").await;
    let permissions = client.permissions(&admin).await.unwrap();
    assert!(permissions.has("/", "Sys.Modify"));
    assert!(permissions.has("/vms/201", "VM.PowerMgmt"));
    assert!(!permissions.has("/vms/201", "VM.Allocate"));
}

#[test]
fn permission_without_propagation_stays_on_its_path() {
    let permissions = pve_client::Permissions::from_json(serde_json::json!({ "/vms": { "VM.Audit": 0 } })).unwrap();
    assert!(permissions.has("/vms", "VM.Audit"));
    assert!(!permissions.has("/vms/201", "VM.Audit"));
}

#[tokio::test]
async fn lists_realms() {
    let (_mock, client) = connect().await;
    let realms = client.realms().await.unwrap();
    assert_eq!(realms.len(), 2);
    assert!(realms.iter().any(|r| r.id == "pam" && r.default));
}
