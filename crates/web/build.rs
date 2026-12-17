//! Recompila quando a interface muda: sem isto, o binário poderia sair sem ela ou com uma versão antiga.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=../../frontend/dist");
}
