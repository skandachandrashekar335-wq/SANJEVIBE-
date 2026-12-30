// SPDX-License-Identifier: GPL-3.0-only
//! Run from a quiet SanjeVibe checkout. Preview by default. Never unlink files.
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

fn git(args: &[&str]) -> io::Result<bool> {
    let res = Command::new("git").args(args).output()?;
    Ok(res.status.success() && res.stdout.trim_ascii().is_empty())
}

fn generated(root: &Path, rel: &str) -> io::Result<bool> {
    let dir = root.join(rel);
    if !dir.is_dir()
        || dir.canonicalize()? != dir
        || !git(&["check-ignore", "-q", "--", rel])?
        || !git(&["ls-files", "--", rel])?
    {
        return Ok(false);
    }
    // Never follow links inside an output directory. Skip likely local data.
    let mut todo = vec![dir];
    while let Some(p) = todo.pop() {
        for entry in fs::read_dir(p)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if name == ".git"
                || name.starts_with(".env")
                || name.contains("keystore")
                || name == "google-services.json"
                || [
                    ".pem",
                    ".key",
                    ".p12",
                    ".jks",
                    ".sqlite",
                    ".db",
                    ".apk",
                    ".ipa",
                    ".dmg",
                    ".aab",
                    ".mobileprovision",
                ]
                .iter()
                .any(|s| name.ends_with(s))
            {
                return Ok(false);
            }
            if entry.file_type()?.is_dir() {
                todo.push(entry.path())
            }
        }
    }
    Ok(true)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let apply = args == ["--apply"];
    if !args.is_empty() && !apply {
        return Err(io::Error::other("usage: clean-builds [--apply]"));
    }
    let root = env::current_dir()?.canonicalize()?;
    if !git(&["rev-parse", "--show-prefix"])?
        || !root.join("crates/sanjevibe-core/Cargo.toml").is_file()
        || !root.join("src-tauri/tauri.conf.json").is_file()
    {
        return Err(io::Error::other("Run at the SanjeVibe Git root"));
    }
    let mut paths = vec!["src-tauri/gen/android/app/build/intermediates".to_owned()];
    for base in ["target", "src-tauri/target"] {
        for arch in [
            "",
            "aarch64-apple-darwin/",
            "x86_64-apple-darwin/",
            "aarch64-apple-ios/",
            "aarch64-apple-ios-sim/",
            "aarch64-linux-android/",
            "armv7-linux-androideabi/",
            "x86_64-linux-android/",
            "i686-linux-android/",
        ] {
            for profile in ["debug", "release"] {
                for leaf in ["deps", "build", "incremental", ".fingerprint"] {
                    paths.push(format!("{base}/{arch}{profile}/{leaf}"));
                }
            }
        }
    }
    let mut destination = None;
    for rel in paths {
        if !generated(&root, &rel)? {
            continue;
        }
        if !Command::new("du").args(["-sh", &rel]).status()?.success() {
            continue;
        }
        if apply {
            if destination.is_none() {
                let trash = PathBuf::from(
                    env::var_os("HOME").ok_or_else(|| io::Error::other("Missing HOME"))?,
                )
                .join(".Trash");
                if !trash.is_dir() || trash.canonicalize()? != trash || trash.starts_with(&root) {
                    return Err(io::Error::other("No local Trash available"));
                }
                let dest = trash.join(format!(
                    "SanjeVibe-builds-{}",
                    SystemTime::now()
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ));
                fs::create_dir(&dest)?;
                println!("Moving to {}", dest.display());
                destination = Some(dest);
            }
            let target = destination.as_ref().unwrap().join(&rel);
            fs::create_dir_all(target.parent().unwrap())?;
            fs::rename(root.join(rel), target)?;
        }
    }
    if !apply {
        println!("Preview only. Stop builds before using --apply.")
    }
    Ok(())
}
