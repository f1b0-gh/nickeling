//! Keep only bounded field paths. Messages and request bodies can contain secrets.
use crate::{adapters::private, require, Result};
use nickel_util::files;
use serde_json::{json, Value};
use std::{
    fs,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

const NAME: &str = "kubernetes-diagnostics.json";

pub(super) fn retain(work: &Path, status: u16, body: &Value) -> Result<()> {
    let Some(causes) = body["details"]["causes"].as_array() else {
        return Ok(());
    };
    let fields: Vec<_> = causes
        .iter()
        .filter_map(|cause| cause["field"].as_str())
        .filter(|field| {
            !field.is_empty() && field.len() <= 512 && !field.chars().any(char::is_control)
        })
        .take(8)
        .collect();
    if fields.is_empty() {
        return Ok(());
    }
    let directory = files::open_directory(work)?;
    require(
        private(&directory.metadata()?, 0o700),
        "Unsafe unit workspace",
    )?;
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let destination = pinned.join(NAME);
    match fs::symlink_metadata(&destination) {
        Ok(meta) => require(
            meta.is_file() && meta.nlink() == 1 && private(&meta, 0o600),
            "Unsafe Kubernetes diagnostic file",
        )?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
    }
    let mut output = tempfile::NamedTempFile::new_in(&pinned)?;
    serde_json::to_writer(
        &mut output,
        &json!({"version":1,"httpStatus":status,"fields":fields}),
    )?;
    output.as_file().sync_all()?;
    output.persist(destination).map_err(|e| e.error)?;
    directory.sync_all()?;
    Ok(())
}
