//! Archive creation and extraction for platform payloads.

use anyhow::{Context, bail};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use std::fs::File;
use std::path::{Path, PathBuf};

use super::support::walk_files;

pub fn archive_name(app: &str, version: &str, platform: &str) -> anyhow::Result<String> {
    match platform {
        "windows-x64" => Ok(format!("{app}-{version}-windows-x64.zip")),
        "linux-x64" => Ok(format!("{app}-{version}-linux.tar.gz")),
        other => bail!("unsupported platform `{other}`"),
    }
}

pub fn archive_format(platform: &str) -> anyhow::Result<&'static str> {
    match platform {
        "windows-x64" => Ok("zip"),
        "linux-x64" => Ok("tar.gz"),
        other => bail!("unsupported platform `{other}`"),
    }
}

/// Create a flat ZIP from the contents of `payload_dir`.
pub fn create_zip(payload_dir: &Path, archive: &Path) -> anyhow::Result<()> {
    if let Some(parent) = archive.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let _ = std::fs::remove_file(archive);
    let file = File::create(archive).with_context(|| format!("create {}", archive.display()))?;
    let mut writer = zip::ZipWriter::new(file);
    let files = walk_files(payload_dir, &[])?;
    if files.is_empty() {
        bail!(
            "{}/ is empty; refusing to write an empty archive",
            payload_dir.display()
        );
    }
    for relative in files {
        let source = payload_dir.join(&relative);
        let name = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        let mode = file_mode(&source);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .unix_permissions(mode);
        writer
            .start_file(name, options)
            .with_context(|| format!("add {} to {}", source.display(), archive.display()))?;
        let mut input =
            File::open(&source).with_context(|| format!("open {}", source.display()))?;
        std::io::copy(&mut input, &mut writer)
            .with_context(|| format!("write {} into {}", source.display(), archive.display()))?;
    }
    writer
        .finish()
        .with_context(|| format!("finish {}", archive.display()))?;
    Ok(())
}

/// Create a gzip-compressed tarball with one top-level directory.
pub fn create_tar_gz(payload_dir: &Path, top_name: &str, archive: &Path) -> anyhow::Result<()> {
    if let Some(parent) = archive.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let _ = std::fs::remove_file(archive);
    let file = File::create(archive).with_context(|| format!("create {}", archive.display()))?;
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    builder.follow_symlinks(false);
    builder
        .append_dir_all(top_name, payload_dir)
        .with_context(|| format!("add {} to {}", payload_dir.display(), archive.display()))?;
    let encoder = builder
        .into_inner()
        .with_context(|| format!("finish {}", archive.display()))?;
    encoder
        .finish()
        .with_context(|| format!("finish {}", archive.display()))?;
    Ok(())
}

/// Extract a ZIP, refusing entries that escape `dest`.
pub fn extract_zip(archive: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    let file = File::open(archive).with_context(|| format!("open {}", archive.display()))?;
    let mut zip =
        zip::ZipArchive::new(file).with_context(|| format!("read zip {}", archive.display()))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .with_context(|| format!("read entry {index} of {}", archive.display()))?;
        let Some(relative) = entry.enclosed_name() else {
            bail!(
                "{} contains an unsafe entry {}",
                archive.display(),
                entry.name()
            );
        };
        if entry.is_dir() {
            continue;
        }
        let target = dest.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        let mut output =
            File::create(&target).with_context(|| format!("create {}", target.display()))?;
        std::io::copy(&mut entry, &mut output)
            .with_context(|| format!("extract {} to {}", entry.name(), target.display()))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                .with_context(|| format!("set mode on {}", target.display()))?;
        }
    }
    Ok(())
}

/// Extract a gzip-compressed tarball. The tar crate refuses members that
/// escape the destination during unpack.
pub fn extract_tar_gz(archive_path: &Path, dest: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dest).with_context(|| format!("create {}", dest.display()))?;
    let file =
        File::open(archive_path).with_context(|| format!("open {}", archive_path.display()))?;
    let decoder = GzDecoder::new(file);
    let mut tar_archive = tar::Archive::new(decoder);
    tar_archive
        .unpack(dest)
        .with_context(|| format!("extract {}", archive_path.display()))
}

/// The single top-level directory of an extracted Linux payload, or `dest`
/// itself for a flat Windows payload.
pub fn payload_root(extracted: &Path) -> anyhow::Result<PathBuf> {
    let mut dirs = Vec::new();
    let mut files = Vec::new();
    for entry in
        std::fs::read_dir(extracted).with_context(|| format!("read {}", extracted.display()))?
    {
        let entry = entry.with_context(|| format!("read {}", extracted.display()))?;
        if entry.path().is_dir() {
            dirs.push(entry.path());
        } else {
            files.push(entry.path());
        }
    }
    if dirs.len() == 1 && files.is_empty() {
        Ok(dirs.remove(0))
    } else {
        Ok(extracted.to_path_buf())
    }
}

fn file_mode(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o777)
            .unwrap_or(0o644)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0o644
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;

    #[test]
    fn zip_and_tar_round_trip_flat_and_nested_payloads() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let payload = tmp.path().join("payload");
        fs::create_dir_all(payload.join("bin")).expect("mkdir");
        fs::write(payload.join("bin/tool"), "tool").expect("write");
        fs::write(payload.join("README.txt"), "readme").expect("write");

        let zip_path = tmp.path().join("flat.zip");
        create_zip(&payload, &zip_path).expect("zip");
        let unpacked = tmp.path().join("unpacked-zip");
        extract_zip(&zip_path, &unpacked).expect("unzip");
        assert_eq!(
            fs::read_to_string(unpacked.join("bin/tool")).expect("read"),
            "tool"
        );
        assert_eq!(payload_root(&unpacked).expect("root"), unpacked);

        let tar_path = tmp.path().join("nested.tar.gz");
        create_tar_gz(&payload, "app-1-linux", &tar_path).expect("tar");
        let unpacked_tar = tmp.path().join("unpacked-tar");
        extract_tar_gz(&tar_path, &unpacked_tar).expect("untar");
        let root = payload_root(&unpacked_tar).expect("root");
        assert_eq!(root.file_name().expect("name"), "app-1-linux");
        assert_eq!(
            fs::read_to_string(root.join("bin/tool")).expect("read"),
            "tool"
        );
        let mut bytes = Vec::new();
        File::open(&tar_path)
            .expect("open")
            .read_to_end(&mut bytes)
            .expect("read");
        assert!(!bytes.is_empty());
    }

    #[test]
    fn zip_rejects_traversal_names() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let archive = tmp.path().join("evil.zip");
        {
            let file = File::create(&archive).expect("create");
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file(
                    "../escape.txt",
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Stored),
                )
                .expect("start");
            std::io::Write::write_all(&mut writer, b"evil").expect("write");
            writer.finish().expect("finish");
        }
        let dest = tmp.path().join("dest");
        let error = extract_zip(&archive, &dest).expect_err("unsafe entry");
        assert!(error.to_string().contains("unsafe entry"), "{error}");
        assert!(!tmp.path().join("escape.txt").exists());
    }
}
