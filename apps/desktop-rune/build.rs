//! `clippi-rune` 的构建脚本：应用版本、构建身份与 Windows 清单。
//!
//! - `CLIPPI_APP_VERSION`：解析 gpui 壳 `apps/desktop-gpui/Cargo.toml` 的 `[package] version`
//!   （版本号单一真值；依赖 crate `clippi-core` 的版本号是 0.0.0，不能用
//!   `env!("CARGO_PKG_VERSION")` 当应用版本）。
//! - `CLIPPI_RUNE_BUILD_ID` / `CLIPPI_RUNE_BUILD_EPOCH`：`startup: clippi-rune …` 日志把运行中的
//!   二进制绑定到确切的源码状态与构建时刻。
//! - Windows 清单：Common Controls v6（`clippi-core` 平台代码依赖）+ PerMonitorV2 感知。

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    for git_file in ["../../.git/HEAD", "../../.git/index"] {
        if std::path::Path::new(git_file).exists() {
            println!("cargo:rerun-if-changed={git_file}");
        }
    }
    embed_app_version();
    embed_build_identity();

    #[cfg(target_os = "windows")]
    embed_manifest();
}

/// Embed the app version from the gpui shell manifest (`[package] version`).
fn embed_app_version() {
    let manifest = std::path::Path::new(
        &std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    )
    .join("../desktop-gpui/Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let text = std::fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
    let root: toml::Value = text
        .parse()
        .unwrap_or_else(|error| panic!("parse {}: {error}", manifest.display()));
    let version = root
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .expect("the gpui shell manifest has package.version");
    println!("cargo:rustc-env=CLIPPI_APP_VERSION={version}");
}

/// Embed the source tree identity and compile time into the binary.
///
/// Best-effort: without git the fields fall back to `unknown` and the build still succeeds.
fn embed_build_identity() {
    let mut identity = "unknown".to_string();
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .stderr(std::process::Stdio::null())
        .output()
        && output.status.success()
    {
        let sha = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !sha.is_empty() {
            let dirty = std::process::Command::new("git")
                .args(["status", "--porcelain"])
                .stderr(std::process::Stdio::null())
                .output()
                .map(|out| !out.stdout.is_empty())
                .unwrap_or(false);
            identity = if dirty { format!("{sha}-dirty") } else { sha };
        }
    }
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=CLIPPI_RUNE_BUILD_ID={identity}");
    println!("cargo:rustc-env=CLIPPI_RUNE_BUILD_EPOCH={epoch}");
}

/// Embed the application manifest into every executable of this crate (bin + test harnesses).
///
/// Plain `rustc-link-arg` (no target selector) is what reaches the bin *and* the lib/bin
/// unit-test harnesses; `rustc-link-arg-tests` is rejected because this package has no
/// integration-test target.
#[cfg(target_os = "windows")]
fn embed_manifest() {
    let manifest = std::path::Path::new(
        &std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    )
    .join("clippi-rune.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}
