use reqwest::{StatusCode, blocking::Response, redirect::Policy};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;

#[cfg(test)]
mod tests;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPOSITORY: &str = match option_env!("DEV_ORCHESTRATOR_RELEASE_REPO") {
    Some(repo) => repo,
    None => "KyuzenStudio/Dev-Orchestrator",
};
const EXE: &str = "dev-orchestrator.exe";
const MAX_DOWNLOAD: usize = 96 * 1024 * 1024;
const MAX_METADATA: u64 = 1024 * 1024;
const CONNECTION: &str = "Could not reach GitHub. Check your connection and try again.";
const INVALID: &str = "Could not verify the release information. Check the release on GitHub.";
const STORAGE: &str =
    "Could not save the update. Check free space and write access to the app folder.";
const INCOMPLETE: &str = "The download was interrupted. Please try again.";

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: usize,
    digest: Option<String>,
}

pub struct Release {
    tag: String,
    size: usize,
    checksum: [u8; 32],
}

pub struct Download {
    tag: String,
    bytes: Vec<u8>,
}

fn fetch(url: String, seconds: u64) -> Result<Response, &'static str> {
    let response = reqwest::blocking::Client::builder()
        .user_agent(concat!("Dev-Orchestrator/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .redirect(Policy::custom(|attempt| {
            if attempt.previous().len() < 4
                && matches!(
                    attempt.url().host_str(),
                    Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(seconds))
        .build()
        .and_then(|client| client.get(url).send())
        .map_err(|_| CONNECTION)?;
    match response.status() {
        StatusCode::OK => Ok(response),
        StatusCode::NOT_FOUND => Err("No public release or download is available on GitHub yet."),
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            Err("GitHub limited access. Please try again later.")
        }
        _ => Err(CONNECTION),
    }
}

pub fn check() -> Result<Option<Release>, &'static str> {
    let response = fetch(
        format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"),
        15,
    )?;
    let mut data = Vec::new();
    response
        .take(MAX_METADATA + 1)
        .read_to_end(&mut data)
        .map_err(|_| CONNECTION)?;
    if data.len() as u64 > MAX_METADATA {
        return Err(INVALID);
    }
    parse(&data, VERSION)
}

fn parse(data: &[u8], current: &str) -> Result<Option<Release>, &'static str> {
    let metadata: Metadata = serde_json::from_slice(data).map_err(|_| INVALID)?;
    let tag = metadata.tag_name;
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(&tag)).map_err(|_| INVALID)?;
    if metadata.draft || metadata.prerelease || !version.pre.is_empty() || !version.build.is_empty()
    {
        return Err(INVALID);
    }
    if version <= Version::parse(current).map_err(|_| INVALID)? {
        return Ok(None);
    }
    let asset = metadata
        .assets
        .into_iter()
        .find(|asset| asset.name == EXE)
        .ok_or(
            "The new release has no Windows app download. Open GitHub for manual installation.",
        )?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .ok_or(INVALID)?;
    if !(64..=MAX_DOWNLOAD).contains(&asset.size)
        || digest.len() != 64
        || !digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(INVALID);
    }
    let mut checksum = [0; 32];
    for (index, byte) in checksum.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digest[index * 2..index * 2 + 2], 16).map_err(|_| INVALID)?;
    }
    Ok(Some(Release {
        tag,
        size: asset.size,
        checksum,
    }))
}

impl Release {
    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn download(self, progress: impl Fn(u8)) -> Result<Download, &'static str> {
        let response = fetch(
            format!(
                "https://github.com/{REPOSITORY}/releases/download/{}/{EXE}",
                self.tag
            ),
            180,
        )?;
        self.verify(response, progress)
    }

    fn verify(
        self,
        mut reader: impl Read,
        progress: impl Fn(u8),
    ) -> Result<Download, &'static str> {
        let mut bytes = vec![0; self.size];
        let mut received = 0;
        for chunk in bytes.chunks_mut(64 * 1024) {
            reader.read_exact(chunk).map_err(|_| INCOMPLETE)?;
            received += chunk.len();
            progress((received * 100 / self.size) as u8);
        }
        if reader.read(&mut [0]).map_err(|_| INCOMPLETE)? != 0
            || Sha256::digest(&bytes)[..] != self.checksum
            || !is_windows_x64(&bytes)
        {
            return Err("The download failed verification. Nothing was installed.");
        }
        Ok(Download {
            tag: self.tag,
            bytes,
        })
    }
}

fn is_windows_x64(bytes: &[u8]) -> bool {
    if bytes.len() < 64 || !bytes.starts_with(b"MZ") {
        return false;
    }
    let offset = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
    bytes
        .get(offset..)
        .is_some_and(|header| header.starts_with(b"PE\0\0\x64\x86"))
}

impl Download {
    pub fn tag(&self) -> &str {
        &self.tag
    }

    pub fn install(self) -> Result<(), &'static str> {
        let exe = std::env::current_exe().map_err(|_| STORAGE)?;
        if cfg!(debug_assertions) || exe.file_name().and_then(|name| name.to_str()) != Some(EXE) {
            return Err("Use the portable release named dev-orchestrator.exe to install updates.");
        }
        let mut staged =
            NamedTempFile::new_in(exe.parent().ok_or(STORAGE)?).map_err(|_| STORAGE)?;
        staged
            .write_all(&self.bytes)
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|_| STORAGE)?;
        replace(&exe, staged.into_temp_path())
    }
}

fn replace(exe: &Path, staged: tempfile::TempPath) -> Result<(), &'static str> {
    let backup = exe.with_file_name(format!("dev-orchestrator-{VERSION}.backup.exe"));
    fs::File::create_new(&backup).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            "A backup for this version already exists. Restart the app or move the backup first."
        }
        _ => STORAGE,
    })?;
    if fs::rename(exe, &backup).is_err() {
        let _ = fs::remove_file(&backup);
        return Err("Windows could not move the running app. Try updating manually from GitHub.");
    }
    if staged.persist_noclobber(exe).is_err() {
        if fs::hard_link(&backup, exe).is_err() {
            return Err(
                "Could not restore the app automatically. Restore dev-orchestrator.exe from the backup in the app folder.",
            );
        }
        let _ = fs::remove_file(backup);
        return Err("Installation failed. The previous version was restored.");
    }
    Ok(())
}
