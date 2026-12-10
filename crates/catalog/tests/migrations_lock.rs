//! Migrations that have shipped must never change: sqlx refuses to start a server whose applied
//! migration's checksum differs from the file. `migrations.lock` records the SHA-384 of every
//! migration; add a line for each new one (`sha384sum crates/catalog/migrations/NNNN_x.sql`) and
//! put further changes in a new migration instead of editing an old one.

use sha2::{Digest, Sha384};

#[test]
fn shipped_migrations_are_unchanged_and_locked() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let lock = std::fs::read_to_string(root.join("migrations.lock")).expect("migrations.lock");
    let locked: std::collections::HashMap<&str, &str> =
        lock.lines().filter_map(|l| l.split_once(' ')).collect();
    let mut files: Vec<_> = std::fs::read_dir(root.join("migrations"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "sql"))
        .collect();
    files.sort();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        let version = name.split('_').next().unwrap().to_owned();
        let sum = hex::encode(Sha384::digest(std::fs::read(&f).unwrap()));
        match locked.get(version.as_str()) {
            Some(want) => assert_eq!(
                *want, sum,
                "{name} changed after it shipped: revert it and put the change in a new migration"
            ),
            None => panic!("{name} is not in migrations.lock: add the line `{version} {sum}`"),
        }
    }
}
