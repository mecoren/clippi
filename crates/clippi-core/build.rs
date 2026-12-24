//! `clippi-core` 的构建脚本。
//!
//! 这里注入应用级的编译期常量。它们定义在本 crate 里，所以必须由**本 crate 的**
//! 构建脚本提供：`cargo:rustc-env=` 只对声明它的那个 package 生效，壳（gpui / rune）
//! 的 build.rs 注入的值在这里读不到。
//!
//! - `CLIPPI_CHANNEL`：发布渠道（`release` / `dev`），规则见 [`embed_channel`]；
//! - `CLIPPI_APP_VERSION` / `CLIPPI_APP_REPOSITORY`：gpui 壳 `apps/desktop-gpui/Cargo.toml`
//!   的 `[package]`。版本号只在那里写一处，见 [`embed_app_identity`]。

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../apps/desktop-gpui/Cargo.toml");
    embed_channel();
    embed_app_identity();
    embed_windows_manifest();

    #[cfg(target_os = "macos")]
    {
        println!("cargo:rustc-link-lib=framework=Vision");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
        // Compile the native ObjC OCR helper
        cc::Build::new()
            .file("src/platform/ocr_helper.m")
            .flag("-fobjc-arc")
            .compile("ocr_helper");
    }
}

/// Embed the build channel (`release` / `dev`) as `CLIPPI_CHANNEL`.
///
/// Only the release pipeline produces a `release` binary: `cargo dist build` runs on
/// GitHub Actions, which sets `GITHUB_ACTIONS=true`, and `CLIPPI_RELEASE=1` is the
/// manual escape hatch for a release built by hand. Everything else — `cargo run`,
/// `cargo build`, `cargo build --release` — is `dev`, which is what keeps a locally
/// built binary out of the installed app's data directory and port. Defaulting to
/// `dev` means a forgotten flag can never publish a binary that writes into the
/// wrong directory; the CI signal covers the pipeline itself.
///
/// Every shell that links this crate gets the same answer, so the gpui shell and the
/// rune shell of one build never disagree about the data directory or the port.
fn embed_channel() {
    let ci = std::env::var("GITHUB_ACTIONS")
        .map(|value| value == "true")
        .unwrap_or(false);
    let explicit = std::env::var("CLIPPI_RELEASE")
        .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
        .unwrap_or(false);
    println!("cargo:rerun-if-env-changed=GITHUB_ACTIONS");
    println!("cargo:rerun-if-env-changed=CLIPPI_RELEASE");
    println!(
        "cargo:rustc-env=CLIPPI_CHANNEL={}",
        if ci || explicit { "release" } else { "dev" }
    );
}

/// Embed the app's version and repository URL, read from the gpui shell manifest.
///
/// `env!("CARGO_PKG_VERSION")` inside this crate would resolve to *this crate's*
/// version, not the app's. The update checker, the config snapshot's `app_version`,
/// the User-Agent and the tray label all need the app's version, so the gpui
/// shell's `[package]` table stays the single source of truth and is parsed here
/// instead of being copied into a second `version = "…"` that a release could
/// forget to bump.
fn embed_app_identity() {
    let manifest = std::path::Path::new(
        &std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    )
    .join("../../apps/desktop-gpui/Cargo.toml");
    let text = std::fs::read_to_string(&manifest)
        .unwrap_or_else(|error| panic!("read {}: {error}", manifest.display()));
    let root: toml::Value = text
        .parse()
        .unwrap_or_else(|error| panic!("parse {}: {error}", manifest.display()));
    let package = root
        .get("package")
        .expect("the gpui shell manifest has a [package] table");
    let string = |key: &str| {
        package
            .get(key)
            .and_then(toml::Value::as_str)
            .unwrap_or_else(|| panic!("the gpui shell manifest has no package.{key}"))
            .to_string()
    };
    println!("cargo:rustc-env=CLIPPI_APP_VERSION={}", string("version"));
    println!(
        "cargo:rustc-env=CLIPPI_APP_REPOSITORY={}",
        string("repository")
    );
}

/// Embed the Common Controls v6 manifest into this crate's test executables.
///
/// The Windows platform code calls `SetWindowSubclass` and friends, which only exist
/// in comctl32 v6. The gpui shell's exe gets the dependency from gpui-pre's embedded
/// manifest, but a dependency's manifest never reaches *this* crate's own test
/// binaries (`cargo:rustc-link-arg-*` only applies to the package that emits it), and
/// without it the test executable dies with `STATUS_ENTRYPOINT_NOT_FOUND` before
/// `main`. `rustc-link-arg` (no target selector) is what reaches the lib's own unit-test harness.
#[cfg(target_os = "windows")]
fn embed_windows_manifest() {
    let manifest = std::path::Path::new(
        &std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    )
    .join("clippi-core.manifest");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}

#[cfg(not(target_os = "windows"))]
fn embed_windows_manifest() {}
