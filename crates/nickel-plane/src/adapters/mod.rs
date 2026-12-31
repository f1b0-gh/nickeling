#[cfg(feature = "edge")]
pub mod edge;
#[cfg(feature = "kubernetes")]
pub mod kubernetes;
#[cfg(feature = "opentofu")]
pub mod opentofu;

#[cfg(any(feature = "opentofu", feature = "kubernetes"))]
fn private(metadata: &std::fs::Metadata, mode: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    // On an fsGroup volume, directories can inherit setgid. It controls
    // group inheritance without granting access to the group.
    let actual = metadata.mode() & 0o7777;
    // SAFETY: geteuid takes no arguments and has no memory effects.
    metadata.uid() == unsafe { libc::geteuid() }
        && (actual == mode || (metadata.is_dir() && actual == (mode | 0o2000)))
}
