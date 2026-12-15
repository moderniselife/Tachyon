//! The git commit this is built from (`TACHYON_COMMIT`), rebuilt when it changes.
fn main() {
    println!("cargo:rerun-if-env-changed=TACHYON_COMMIT");
    let commit = std::env::var("TACHYON_COMMIT").unwrap_or_default();
    let short: String = commit.chars().take(12).collect();
    let version = if short.is_empty() {
        env!("CARGO_PKG_VERSION").to_owned()
    } else {
        format!("{} ({short})", env!("CARGO_PKG_VERSION"))
    };
    println!("cargo:rustc-env=TACHYON_VERSION_LONG={version}");
}
