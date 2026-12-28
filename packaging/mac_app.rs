//! Makes "dist/Disk Cleaner.app" for Intel and Apple Silicon. On a Mac: `cargo run --example mac_app`
use std::fs;
use std::process::Command;

fn run(cmd: &str, args: &[&str]) {
    let ok = Command::new(cmd).args(args).status().unwrap_or_else(|e| panic!("{cmd}: {e}")).success();
    assert!(ok, "{cmd} {args:?} failed");
}

fn main() {
    let app = "dist/Disk Cleaner.app";
    let exe = format!("{app}/Contents/MacOS/disk-cleaner");
    let out = std::env::var("CARGO_TARGET_DIR").unwrap_or("target".into());
    let kinds = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
    run("rustup", &["target", "add", kinds[0], kinds[1]]);
    // Both in one go, so they are built next to each other.
    run("cargo", &["build", "--release", "--locked", "--target", kinds[0], "--target", kinds[1]]);
    fs::create_dir_all(format!("{app}/Contents/MacOS")).unwrap();
    let [arm, intel] = kinds.map(|k| format!("{out}/{k}/release/disk-cleaner"));
    run("lipo", &["-create", "-output", &exe, &arm, &intel]);
    let version = env!("CARGO_PKG_VERSION");
    let info = [
        ("CFBundleExecutable", "disk-cleaner"),
        ("CFBundleIdentifier", "io.github.highimartist.disk-cleaner"),
        ("CFBundleName", "Disk Cleaner"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("LSMinimumSystemVersion", "11.0"),
    ];
    let lines: String = info.iter().map(|(k, v)| format!("  <key>{k}</key><string>{v}</string>\n")).collect();
    let head = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">";
    let plist = format!(
        "{head}\n<plist version=\"1.0\">\n<dict>\n{lines}  <key>NSHighResolutionCapable</key><true/>\n</dict>\n</plist>\n"
    );
    fs::write(format!("{app}/Contents/Info.plist"), plist).unwrap();
    // Signed for this Mac only. Other Macs ask for a right click and Open the first time.
    run("codesign", &["--force", "--sign", "-", app]);
    println!("{app}");
}
