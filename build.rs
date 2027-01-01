use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=NEPOS_BUILD_CHANNEL");
    let channel = env::var("NEPOS_BUILD_CHANNEL").unwrap_or_else(|_| "development".into());
    if !matches!(channel.as_str(), "development" | "beta" | "rc" | "stable") {
        panic!("NEPOS_BUILD_CHANNEL must be development, beta, rc, or stable");
    }
    println!("cargo:rustc-env=NEPOS_BUILD_CHANNEL={channel}");
}
