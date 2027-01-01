use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=NEPOS_BUILD_CHANNEL");
    println!("cargo:rerun-if-env-changed=NEPOS_BUILD_NUMBER");
    println!("cargo:rerun-if-changed=linker.ld");
    let channel = env::var("NEPOS_BUILD_CHANNEL").unwrap_or_else(|_| "development".into());
    if !matches!(channel.as_str(), "development" | "beta" | "rc" | "stable") {
        panic!("NEPOS_BUILD_CHANNEL must be development, beta, rc, or stable");
    }
    println!("cargo:rustc-env=NEPOS_BUILD_CHANNEL={channel}");
    let build_number = env::var("NEPOS_BUILD_NUMBER").unwrap_or_else(|_| "local".into());
    if build_number.is_empty()
        || build_number.len() > 32
        || !build_number
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
    {
        panic!("NEPOS_BUILD_NUMBER must be 1-32 ASCII letters, digits, '.', '-' or '_'");
    }
    println!("cargo:rustc-env=NEPOS_BUILD_NUMBER={build_number}");
}
