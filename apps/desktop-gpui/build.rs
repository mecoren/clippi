fn main() {
    // Ensure rebuilds when translation files change.
    println!("cargo:rerun-if-changed=lang");

    // Re-run when anything that changes the build identity changes, so
    // `build=<sha>-dirty` and `built=<time>` in the startup log always describe
    // the binary that is actually running.
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=../../crates/clippi-core/src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    for git_file in ["../../.git/HEAD", "../../.git/index"] {
        if std::path::Path::new(git_file).exists() {
            println!("cargo:rerun-if-changed={git_file}");
        }
    }
    // The channel (`CLIPPI_CHANNEL`) is embedded by `crates/clippi-core/build.rs`:
    // `core::channel` lives there and `cargo:rustc-env=` only reaches the package
    // whose build script emitted it.
    embed_build_identity();
    embed_release_notes();

    #[cfg(target_os = "windows")]
    {
        // gpui-kit 0.9 的组件树（Root → Base → 视图）比 gpui-component 0.5
        // 更深，debug 构建的单层渲染栈帧也更大：Windows 默认 1MB 主线程栈
        // 在首帧渲染时溢出（M0 冒烟实测）。32MB 为纯保留地址空间，按需提交，
        // 不增加常驻内存。仅影响 bin 目标的链接参数，不改 profile。
        println!("cargo:rustc-link-arg-bins=/STACK:33554432");

        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/LOGO_notext.ico");
        res.set("FileDescription", "Clippi");
        res.set("ProductName", "Clippi");
        res.set("OriginalFilename", "clippi.exe");
        res.compile().expect("Failed to compile Windows resources");
    }
}

/// Package just this version's changelog so the settings page works offline.
fn embed_release_notes() {
    println!("cargo:rerun-if-changed=../../RELEASES.md");
    let changelog = std::fs::read_to_string("../../RELEASES.md").expect("read RELEASES.md");
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let find_notes = |version: &str| {
        let mut lines = changelog.trim_start_matches('\u{feff}').lines();
        lines.find(|line| {
            let mut words = line.split_whitespace();
            words.next() == Some("#")
                && words.next() == Some("Version")
                && words
                    .next()
                    .is_some_and(|value| value.trim_start_matches('v') == version)
        })?;
        Some(
            lines
                .take_while(|line| {
                    let line = line.trim();
                    line != "---" && !line.starts_with("# Version ")
                })
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_owned(),
        )
    };
    let notes = find_notes(&version)
        .or_else(|| {
            version
                .split_once('-')
                .and_then(|(base, _)| find_notes(base))
        })
        .unwrap_or_default();
    let out_dir =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(out_dir.join("release-notes.md"), notes).expect("write embedded release notes");
}

/// Embed the source tree identity and compile time into the binary.
///
/// `startup: clippi … build=… built=…` is what lets a user report and its log
/// be tied to an exact binary: the old log only carried the package version
/// (0.5.3), so a locally rebuilt debug binary and a release build were
/// indistinguishable. Best-effort: without git the fields fall back to
/// `unknown`, and the build never fails because of it.
fn embed_build_identity() {
    let mut identity = "unknown".to_string();
    if let Ok(output) = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .stderr(std::process::Stdio::null())
        .output()
    {
        if output.status.success() {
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
    }

    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);

    println!("cargo:rustc-env=CLIPPI_BUILD_ID={identity}");
    println!("cargo:rustc-env=CLIPPI_BUILD_EPOCH={epoch}");
}
