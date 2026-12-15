fn main() {
    println!("cargo::rustc-check-cfg=cfg(__do_not_set_zed_release_channel)");
    println!("cargo::rerun-if-env-changed=ZED_RELEASE_CHANNEL");
    println!("cargo::rerun-if-env-changed=ZED_APP_VERSION");
    println!("cargo::rerun-if-env-changed=NGINIZ_DEFAULT_CHANNEL");

    if let Ok(version) = std::env::var("ZED_APP_VERSION") {
        println!("cargo::rustc-env=NGINIZ_COMPILED_VERSION={version}");
    }

    let default_channel = match std::env::var("NGINIZ_DEFAULT_CHANNEL").as_deref() {
        Ok("stable") => "stable",
        _ => "dev",
    };
    println!("cargo::rustc-env=NGINIZ_COMPILED_CHANNEL={default_channel}");

    // Enabling this `cfg` will cause a runtime panic if the
    // `ZED_RELEASE_CHANNEL` env var is not also set. TLDR: don't set the `cfg`
    // directly, just set the env var (hence the name).
    if std::env::var("ZED_RELEASE_CHANNEL").is_ok() {
        println!("cargo::rustc-cfg=__do_not_set_zed_release_channel");
    }
}
