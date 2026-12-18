//! Liga a configuração `lab` só com `PROXHAVEN_LAB=1` no Linux. Sem ela, os testes ficam ignorados.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(lab)");
    println!("cargo::rerun-if-env-changed=PROXHAVEN_LAB");
    let linux = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux");
    if linux && std::env::var("PROXHAVEN_LAB").is_ok_and(|value| value == "1") {
        println!("cargo::rustc-cfg=lab");
    }
}
