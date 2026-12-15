fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RELEASE_CHANNEL");
    println!("cargo:rerun-if-env-changed=GITHUB_RUN_NUMBER");

    // build scripts run on the host, so use the target reported by Cargo when
    // cross-compiling from Linux.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resources::compile(true).expect("failed to compile Windows resources");
    }
}
