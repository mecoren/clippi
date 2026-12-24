fn main() {
    println!("cargo:rerun-if-changed=../../apps/desktop-gpui/Cargo.toml");
    let manifest = std::fs::read_to_string("../../apps/desktop-gpui/Cargo.toml")
        .expect("read gpui Cargo.toml");
    let value: toml::Value = manifest.parse().expect("parse gpui Cargo.toml");
    let version = value["package"]["version"]
        .as_str()
        .expect("gpui package.version");
    println!("cargo:rustc-env=CLIPPI_APP_VERSION={version}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=CLIPPI_NSH_BUILD_EPOCH={epoch}");
    let sha = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".to_owned());
    println!("cargo:rustc-env=CLIPPI_NSH_BUILD_ID={sha}");
}
