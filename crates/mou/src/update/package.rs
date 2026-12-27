//! The feed describes an update. Only the pinned code signature can authorize installing it.
//! All subprocesses, downloads and file operations here run on the update worker.

use serde::Deserialize;
use std::collections::BTreeSet;
use std::fs::{self, File, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

const REPOSITORY: &str = "https://github.com/minhtrii31/mou";
const FEED_LIMIT: u64 = 64 * 1024;
const ZIP_LIMIT: u64 = 32 * 1024 * 1024;
const APP_LIMIT: u64 = 64 * 1024 * 1024;
const ZIP: &str = "mou.zip";
// The requirement is ours. A downloaded app can choose its own designated requirement.
const REQUIREMENT: &str =
    r#"-R=identifier "local.mou.app" and certificate leaf = H"10b5151d4f93cd644760f8a64aa0a9c91ab0e3f5""#;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Error {
    Network,
    Http,
    Disk,
    Invalid,
    Signature,
    Version,
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Disk
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct Release {
    pub version: String,
    pub en: String,
    pub vi: String,
    pub size: u64,
    pub sha256: String,
}

/// Only stable, canonical versions can become part of a download URL.
pub(super) fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts.next()?;
        if (part.len() > 1 && part.starts_with('0')) || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

fn notes(text: &str) -> bool {
    !text.trim().is_empty()
        && text.chars().count() <= 400
        && text.split('\n').count() <= 8
        && text.chars().all(|c| c == '\n' || !c.is_control())
}

impl Release {
    fn validate(&self) -> Result<[u32; 3], Error> {
        if !(1..=ZIP_LIMIT).contains(&self.size)
            || self.sha256.len() != 64
            || !self.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            || !notes(&self.en)
            || !notes(&self.vi)
        {
            return Err(Error::Invalid);
        }
        version(&self.version).ok_or(Error::Version)
    }
}

fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    cmd.env_clear().stdin(Stdio::null()).stderr(Stdio::null());
    cmd
}

/// Bound even a stream with no advertised length, and reap the child on disk errors as well.
fn pipe(cmd: &mut Command, out: &mut impl Write, limit: u64, failure: Error) -> Result<u64, Error> {
    let mut child = cmd.stdout(Stdio::piped()).spawn().map_err(|_| failure)?;
    let copied = io::copy(&mut child.stdout.take().unwrap().take(limit + 1), out);
    if !matches!(copied, Ok(n) if n <= limit) {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| failure)?;
    let n = copied?;
    if n > limit {
        return Err(Error::Invalid);
    }
    if !status.success() {
        return Err(match (failure, status.code()) {
            (Error::Network, Some(22 | 47)) => Error::Http,
            (Error::Network, Some(63)) => Error::Invalid,
            _ => failure,
        });
    }
    Ok(n)
}

fn server() -> (String, &'static str) {
    #[cfg(feature = "update-test")]
    if std::env::var_os("MOU_HOME").is_some_and(|h| !h.is_empty())
        && let Ok(url) = std::env::var("MOU_UPDATE_URL")
    {
        return (url, "=http,https");
    }
    (REPOSITORY.to_owned(), "=https")
}

fn download(path: &str, out: &mut impl Write, limit: u64, seconds: &str) -> Result<u64, Error> {
    let (base, protocols) = server();
    let mut curl = command("/usr/bin/curl");
    // -q must come first. Ignore any curl configuration, credentials, cookies and proxy environment.
    curl.args(["-q", "--globoff", "--silent", "--fail", "--location", "--max-redirs", "5"])
        .args(["--proto", protocols, "--proto-redir", protocols, "--user-agent", "mou"])
        .args(["--connect-timeout", "10", "--max-time", seconds, "--max-filesize"])
        .arg(limit.to_string())
        .arg("--url")
        .arg(format!("{base}/releases/{path}"));
    pipe(&mut curl, out, limit, Error::Network)
}

pub(super) fn check() -> Result<Release, Error> {
    let mut bytes = Vec::new();
    download("latest/download/update.json", &mut bytes, FEED_LIMIT, "30")?;
    let release: Release = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    release.validate()?;
    Ok(release)
}

fn digest_matches(zip: &Path, expected: &str) -> Result<bool, Error> {
    let result =
        command("/usr/bin/openssl").args(["dgst", "-sha256", "-r"]).stdin(File::open(zip)?).output()?;
    Ok(result.status.success()
        && String::from_utf8_lossy(&result.stdout)
            .split_whitespace()
            .next()
            .is_some_and(|hash| hash.eq_ignore_ascii_case(expected)))
}

const FILES: &[(&str, u32)] = &[
    ("Info.plist", 0o644),
    ("PkgInfo", 0o644),
    ("MacOS/mou", 0o755),
    ("Helpers/mou-uninstall", 0o755),
    ("Resources/mou.icns", 0o644),
    ("Resources/Licenses.txt", 0o644),
    ("Resources/en.lproj/InfoPlist.strings", 0o644),
    ("Resources/vi.lproj/InfoPlist.strings", 0o644),
    ("_CodeSignature/CodeResources", 0o644),
];

/// Directory records are optional. Every file must be present exactly once.
fn members(listing: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(listing) else { return false };
    let mut expected: BTreeSet<_> = FILES.iter().map(|&(name, _)| name).collect();
    for entry in text.lines() {
        if entry == "mou.app/" {
            continue;
        }
        let Some(name) = entry.strip_prefix("mou.app/Contents/") else { return false };
        if entry.ends_with('/') && FILES.iter().any(|(file, _)| file.starts_with(name)) {
            continue;
        }
        if !expected.remove(name) {
            return false;
        }
    }
    expected.is_empty()
}

/// Never let archive paths, links, permissions or metadata decide what to write. The only data
/// we take from unzip are the bytes of these specific files, under a private, fresh directory.
fn extract(folder: &Path) -> Result<(), Error> {
    let mut listing = Vec::new();
    let mut list = command("/usr/bin/unzip");
    list.current_dir(folder).args(["-Z1", ZIP]);
    pipe(&mut list, &mut listing, 4096, Error::Invalid)?;
    if !members(&listing) {
        return Err(Error::Invalid);
    }
    let root = folder.join("mou.app/Contents");
    let dirs = [
        folder.join("mou.app"),
        root.clone(),
        root.join("MacOS"),
        root.join("Helpers"),
        root.join("Resources"),
        root.join("Resources/en.lproj"),
        root.join("Resources/vi.lproj"),
        root.join("_CodeSignature"),
    ];
    for dir in &dirs {
        fs::create_dir(dir)?;
        fs::set_permissions(dir, Permissions::from_mode(0o755))?;
    }
    let mut remaining = APP_LIMIT;
    for &(name, mode) in FILES {
        let mut file = File::create_new(root.join(name))?;
        let mut unzip = command("/usr/bin/unzip");
        unzip.current_dir(folder).args(["-p", "-P", "", ZIP]).arg(format!("mou.app/Contents/{name}"));
        let written = pipe(&mut unzip, &mut file, remaining, Error::Invalid)?;
        if written == 0 {
            return Err(Error::Invalid);
        }
        remaining -= written;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.sync_all()?;
    }
    for dir in dirs.iter().rev() {
        File::open(dir)?.sync_all()?;
    }
    File::open(folder)?.sync_all()?;
    Ok(())
}

pub(super) fn verify(bundle: &Path, expected: &str) -> Result<(), Error> {
    if !bundle.symlink_metadata()?.is_dir() {
        return Err(Error::Invalid);
    }
    let signed = command("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict", "--all-architectures", REQUIREMENT])
        .arg(bundle)
        .stdout(Stdio::null())
        .status()
        .map_err(|_| Error::Signature)?;
    if !signed.success() {
        return Err(Error::Signature);
    }
    let plist = command("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(bundle.join("Contents/Info.plist"))
        .output()?;
    let info: serde_json::Value = serde_json::from_slice(&plist.stdout).map_err(|_| Error::Invalid)?;
    if !plist.status.success()
        || info["CFBundleIdentifier"] != crate::BUNDLE_ID
        || info["CFBundleExecutable"] != "mou"
    {
        return Err(Error::Invalid);
    }
    if version(expected).is_none()
        || info["CFBundleVersion"] != expected
        || info["CFBundleShortVersionString"] != expected
    {
        return Err(Error::Version);
    }
    Ok(())
}

/// The caller owns the private staging folder and removes it on failure.
pub(super) fn prepare(release: &Release, folder: &Path) -> Result<(), Error> {
    if release.validate()? <= version(env!("CARGO_PKG_VERSION")).ok_or(Error::Version)? {
        return Err(Error::Version);
    }
    if !folder.symlink_metadata()?.is_dir() {
        return Err(Error::Disk);
    }
    let v = &release.version;
    let path = format!("download/v{v}/mou-{v}.zip");
    let zip = folder.join(ZIP);
    let mut file = File::create_new(&zip)?;
    if download(&path, &mut file, release.size, "180")? != release.size {
        return Err(Error::Invalid);
    }
    file.sync_all()?;
    drop(file);
    if !digest_matches(&zip, &release.sha256)? {
        return Err(Error::Invalid);
    }
    extract(folder)?;
    verify(&folder.join("mou.app"), v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Release {
        Release {
            version: env!("CARGO_PKG_VERSION").into(),
            en: "What changed".into(),
            vi: "Có gì mới".into(),
            size: 1,
            sha256: "aB".repeat(32),
        }
    }

    #[test]
    fn only_canonical_stable_versions_sort_numerically() {
        assert_eq!(version("0.2.10"), Some([0, 2, 10]));
        assert!(version("1.10.0") > version("1.9.99"));
        for bad in [
            "",
            "1",
            "1.2",
            "1..2",
            "1.2.3.",
            "0.00.1",
            "1.0.0-beta",
            "1.0.0+build",
            "1.2.3 ",
            "+1.2.3",
            "v1.2.3",
            "4294967296.0.0",
            "1.0.0/..",
        ] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn bound_both_translations_and_the_download() {
        let mut r = release();
        r.vi = "ế".repeat(400);
        assert!(r.validate().is_ok());
        r.vi.push('a');
        assert_eq!(r.validate(), Err(Error::Invalid));
        for bad in ["", "  ", "one\ttwo", "one\0two", "1\n2\n3\n4\n5\n6\n7\n8\n9"] {
            assert!(!notes(bad));
        }
        for size in [0, ZIP_LIMIT + 1] {
            assert_eq!(Release { size, ..release() }.validate(), Err(Error::Invalid));
        }
        for sha256 in ["0".repeat(63), "z".repeat(64)] {
            assert_eq!(Release { sha256, ..release() }.validate(), Err(Error::Invalid));
        }
    }

    #[test]
    fn reject_replays_before_touching_disk_or_network() {
        let mut r = release();
        assert_eq!(prepare(&r, Path::new("")), Err(Error::Version));
        r.version = "0.0.0".into();
        assert_eq!(prepare(&r, Path::new("")), Err(Error::Version));
    }

    #[test]
    fn reject_duplicate_missing_and_unexpected_members() {
        let mut list = "mou.app/\nmou.app/Contents/\nmou.app/Contents/Resources/\n".to_owned();
        assert!(!members(list.as_bytes()));
        for (name, _) in FILES {
            list.push_str(&format!("mou.app/Contents/{name}\n"));
        }
        assert!(members(list.as_bytes()));
        for extra in ["../x", "/x", "mou.app/Contents/PkgInfo", "mou.app/Contents/Helpers/other"] {
            assert!(!members(format!("{list}{extra}\n").as_bytes()));
        }
    }

    #[test]
    fn stage_only_regular_files_with_known_modes_and_refuse_an_unsigned_app() {
        let folder = std::env::temp_dir().join(format!("mou-zip-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let source = folder.join("source");
        for (name, _) in FILES {
            let file = source.join("mou.app/Contents").join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, name).unwrap();
        }
        let zip = folder.join(ZIP);
        let status = command("/usr/bin/zip")
            .current_dir(source)
            .arg("-Xqr")
            .arg(&zip)
            .arg("mou.app")
            .status()
            .unwrap();
        assert!(status.success());
        assert!(!digest_matches(&zip, &"0".repeat(64)).unwrap());
        extract(&folder).unwrap();
        let bundle = folder.join("mou.app");
        for &(name, mode) in FILES {
            let file = bundle.join("Contents").join(name);
            let meta = file.symlink_metadata().unwrap();
            assert!(meta.is_file());
            assert_eq!(meta.permissions().mode() & 0o7777, mode);
            assert_eq!(fs::read_to_string(file).unwrap(), name);
        }
        assert_eq!(verify(&bundle, "1.2.3"), Err(Error::Signature));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn bound_a_stream_even_without_a_length() {
        let mut output = Vec::new();
        let mut cmd = command("/usr/bin/printf");
        cmd.arg("123456789");
        assert_eq!(pipe(&mut cmd, &mut output, 4, Error::Invalid), Err(Error::Invalid));
        assert!(output.len() <= 5);
    }
}
