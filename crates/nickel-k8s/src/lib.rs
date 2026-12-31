//! Offline Kubernetes application composition using pinned Nickel contracts.
//! Cluster admission and runtime availability remain separate validation steps.
mod model;
use model::require;
pub use model::Target;
use nickel_util::{
    error::Result,
    evaluation::{evaluate_bundled, BundleEvaluationRequest, LibraryBundle, LibraryContract},
    files, json,
    sources::{self, Snapshot, Sources},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub struct Request {
    pub config: PathBuf,
    pub resources: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Lock {
    pub version: u32,
    pub target: Target,
    pub configuration_sha256: String,
    pub manifest_sha256: String,
    pub modules_sha256: BTreeMap<String, String>,
    pub libraries_sha256: BTreeMap<String, BTreeMap<String, String>>,
    pub recipes: Snapshot,
    pub evaluator: String,
    pub flake_lock_sha256: String,
}

pub struct Checked {
    pub target: Target,
    pub manifest: Value,
    pub lock: Lock,
}

// The whole manifest is pinned, including its source revisions and input hashes.
// Only the files shipped with the compiler need individual checks at runtime.
#[derive(Deserialize)]
struct Provenance {
    files: BTreeMap<String, String>,
    license_sha256: String,
}

fn verify_contracts(
    root: &Path,
    recipes: &Snapshot,
    directory: &str,
    modules: &str,
    expected: &str,
) -> Result<()> {
    let path = format!("nickel/contracts/{directory}");
    let manifest = files::read_limited(&root.join(&path).join("provenance.json"), 1024 * 1024)?;
    require(
        files::hash(&manifest) == expected,
        format!("Unsupported contract provenance: {directory}"),
    )?;
    let provenance: Provenance = serde_json::from_value(json::parse(&manifest)?)?;
    for (name, digest) in provenance.files {
        sources::relative_path(&name)?;
        require(
            name.ends_with(".ncl")
                && recipes
                    .get(&format!("{path}/{modules}{name}"))
                    .is_some_and(|file| file.sha256 == digest),
            format!("Contract integrity mismatch: {directory}/{name}"),
        )?;
    }
    require(
        recipes
            .get(&format!("{path}/LICENSE"))
            .is_some_and(|file| file.sha256 == provenance.license_sha256),
        format!("Contract license integrity mismatch: {directory}"),
    )
}

fn verify_resources(root: &Path, recipes: &Snapshot) -> Result<bool> {
    // Older locks must still render with the exact libraries they fingerprinted.
    // Those single-version contracts cannot validate a 1.37 target, even when
    // the caller supplies the target as raw JSON instead of using a profile.
    let bundle = recipes
        .get("nickel/bundle.ncl")
        .map(|file| file.sha256.as_str());
    const RELEASE_BUNDLE: &str = "17a46a0fb5308d4002c307af9ca73381421446fb4f7337ef3082a6c7cc909c1e";
    const JOBS_BUNDLE: &str = "6f1f9d69c32c4afa9f4ebcdd58f913d79e7de99039ebc8d2af6082c3739ede8f";
    const CURRENT_BUNDLE: &str = "3611bdea28a72f4367dbbaf1632c114ef02f6963b77f845fb9b31277494fa5d4";
    require(
        matches!(bundle, Some(RELEASE_BUNDLE | JOBS_BUNDLE | CURRENT_BUNDLE)),
        "Unrecognized Kubernetes bundle contract",
    )?;
    let legacy = bundle != Some(CURRENT_BUNDLE);
    let upstream = if bundle == Some(RELEASE_BUNDLE) {
        // The 0.1.0 archive predates the Job contract.
        "c58404cdc79c191dd24711052476006bccc2286de22422c7618ab551103590da"
    } else {
        "f57abc001fe10e47bb20cf59900f1b747ca65fc8b993e1001f25dc05e8c169ce"
    };
    verify_contracts(root, recipes, "upstream", "v1.34.0/", upstream)?;
    if !legacy {
        verify_contracts(
            root,
            recipes,
            "v1.37.0",
            "",
            "603bf7e5ae42ab9ee73e3f6c84d096e5830023899c4e5e87d9d34594fc04c849",
        )?;
    }
    Ok(legacy)
}

pub fn check(request: &Request) -> Result<Checked> {
    let config = files::absolute(&request.config)?;
    let resources = files::absolute(&request.resources)?;
    let staging = tempfile::tempdir()?;
    // Only explicitly selected public recipes reach Nix's globally readable store.
    let recipes = sources::snapshot(
        &resources,
        &Sources {
            include: vec!["flake.nix".into(), "flake.lock".into(), "nickel".into()],
            exclude: vec![],
        },
        Some(staging.path()),
    )?;
    let legacy = verify_resources(staging.path(), &recipes)?;
    let root = staging.path().join("nickel");
    let libraries = [LibraryBundle {
        name: "nickel-k8s",
        root: &root,
    }];
    let evaluated = evaluate_bundled(&BundleEvaluationRequest {
        entry: &config,
        nix: staging.path(),
        libraries: &libraries,
        contract: Some(LibraryContract {
            library: "nickel-k8s",
            entry: Path::new("bundle.ncl"),
        }),
    })?;
    let evaluation = evaluated.evaluation;
    let configuration_sha256 = files::hash(&serde_json::to_vec(&evaluation.value)?);
    let bundle: model::Bundle = serde_json::from_value(evaluation.value)?;
    require(
        !legacy || bundle.target.schema_version == "1.34.0",
        "These legacy resources only validate the Kubernetes 1.34.0 schema",
    )?;
    let (target, manifest) = model::normalize(bundle)?;
    let lock = Lock {
        version: 1,
        target: target.clone(),
        configuration_sha256,
        manifest_sha256: files::hash(&serde_json::to_vec(&manifest)?),
        modules_sha256: evaluation.modules_sha256,
        libraries_sha256: evaluated.libraries_sha256,
        recipes,
        evaluator: evaluation.evaluator,
        flake_lock_sha256: evaluation.flake_lock_sha256,
    };
    Ok(Checked {
        target,
        manifest,
        lock,
    })
}

/// Return a deterministic Kubernetes List; an explicit lock rejects any drift.
pub fn render(request: &Request, lock_path: Option<&Path>) -> Result<Value> {
    let checked = check(request)?;
    if let Some(path) = lock_path {
        let recorded: Lock =
            serde_json::from_value(json::parse(&files::read_limited(path, 4 * 1024 * 1024)?)?)?;
        require(recorded==checked.lock,"Manifest lock is stale or incompatible; review changes and create a new lock explicitly")?;
    }
    Ok(checked.manifest)
}

pub fn lock(request: &Request) -> Result<Lock> {
    Ok(check(request)?.lock)
}

/// Validate already evaluated composition data through the same confined contracts.
pub fn check_value(value: &Value, resources: &Path) -> Result<Checked> {
    let entry = nickel_util::evaluation::json_entry(value)?;
    check(&Request {
        config: entry.path().join("value.ncl"),
        resources: resources.into(),
    })
}
