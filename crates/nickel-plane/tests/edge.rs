#![cfg(feature = "edge")]
use nickel_plane::{
    adapters::edge::Edge,
    backend::{Backend, Context, OperationCheckpoint, OperationJournal, Readiness, RecoveryReason},
    model::Instance,
    targets::{EdgeTarget, Target, Targets},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn private_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(path)
}

fn fixture(root: &Path) -> TestResult<(EdgeTarget, Context)> {
    let directory = root.join("management");
    private_dir(&directory)?;
    let target = EdgeTarget {
        tenant: "tenant".into(),
        deployment: "service".into(),
        edge: "edge".into(),
        directory: directory.clone(),
    };
    let artifact = json!({"tenant":"tenant","deployment":"service","edge":"edge",
        "commit":"a".repeat(40),"release":format!("sha256:{}", "1".repeat(64))});
    let ctx = Context {
        owner: "store".into(),
        instance: "tenant".into(),
        unit_id: "service".into(),
        revision: "revision".into(),
        unit: serde_json::from_value(json!({"backend":"edge",
            "target":"site","configuration": artifact}))?,
        artifact,
        artifact_sha256: "sha".into(),
        inventory: serde_json::Value::Null,
        interrupted: None,
        recovery: None,
        work: root.to_path_buf(),
        engine_version: None,
        provider_lock: None,
    };
    Ok((target, ctx))
}

#[test]
fn targets_and_releases_require_an_exact_enrollment() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, ctx) = fixture(root.path())?;
    let catalog = json!({"version":1,"targets":{"site":{"backend":"edge","config":target}}});
    let targets: Targets = serde_json::from_value(catalog)?;
    assert!(targets.registry()?.contains_key("site"));
    let site = &targets.targets["site"];
    site.authorize("tenant", "service", &ctx.unit)?;
    assert!(site.authorize("other", "service", &ctx.unit).is_err());
    assert!(site.authorize("tenant", "other", &ctx.unit).is_err());
    for (field, invalid) in [
        ("tenant", "other"),
        ("edge", "other"),
        ("deployment", "other"),
        ("commit", "abcd"),
        ("release", "latest"),
        ("extra", "unexpected"),
    ] {
        let mut unit = ctx.unit.clone();
        unit.configuration[field] = json!(invalid);
        assert!(
            site.authorize("tenant", "service", &unit).is_err(),
            "{field}"
        );
    }
    for directory in ["relative", "/srv/site/../escape"] {
        let mut invalid = target.clone();
        invalid.directory = directory.into();
        let mut catalog = targets.clone();
        catalog.targets.insert("site".into(), Target::Edge(invalid));
        assert!(catalog.validate().is_err());
    }
    fs::set_permissions(&target.directory, fs::Permissions::from_mode(0o755))?;
    assert!(Edge::new(target).is_err());
    Ok(())
}

#[test]
fn release_identity_cannot_be_overwritten_by_bindings() -> TestResult {
    let root = tempfile::tempdir()?;
    let (_, ctx) = fixture(root.path())?;
    let desired = json!({
        "apiVersion":"nickel-plane/v1", "id":"tenant",
        "composition":{"name":"update","version":"1"},
        "units":{
            "service":ctx.unit,
            "source":{"backend":"kubernetes","target":"cluster","configuration":{},
                "outputs":{"digest":{"pointer":"/digest"}}}
        }
    });
    let targets = BTreeSet::from(["site".into(), "cluster".into()]);
    let validate = |v| serde_json::from_value::<Instance>(v)?.validate(&targets);
    validate(desired.clone())?;
    for (field, invalid) in [
        (
            "bindings",
            json!([{"fromUnit":"source","output":"digest","to":"/release"}]),
        ),
        ("outputs", json!({"digest":{"pointer":"/release"}})),
        ("schema", json!("schema")),
    ] {
        let mut changed = desired.clone();
        changed["units"]["service"][field] = invalid;
        assert!(validate(changed).is_err());
    }
    let mut deletion = desired;
    deletion["policy"] = json!({"mode":"manage","deletion":"delete","allowDelete":true});
    assert!(validate(deletion).is_err());
    Ok(())
}

#[test]
fn read_only_plan_and_recovery_keep_the_published_generation() -> TestResult {
    let tenant = tempfile::tempdir()?;
    let (target, mut ctx) = fixture(tenant.path())?;
    let mut edge = Edge::new(target.clone())?;
    let initial = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &initial, "op")?;
    assert_eq!(fs::read_dir(&target.directory)?.count(), 0);
    assert_eq!(
        edge.execute_change(&ctx, &plan)?.readiness,
        Readiness::NotReady
    );
    // Process dies before Nickeling commits the new inventory. Only its running operation survives.
    ctx.interrupted = Some(plan.clone());
    let mut restarted = Edge::new(target.clone())?;
    let observation = restarted.observe(&ctx)?;
    assert_eq!(observation.inventory, plan.payload);
    assert!(!restarted.drift_requires_change(&observation));
    let mut report = plan.payload.clone();
    report["phase"] = json!("ready");
    report["observed"] =
        json!({"health":true, "runningRelease":format!("sha256:{}","2".repeat(64))});
    fs::write(
        target.directory.join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    assert_eq!(restarted.observe(&ctx)?.readiness, Readiness::NotReady);
    report["observed"]["runningRelease"] = report["release"].clone();
    fs::write(
        target.directory.join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    assert_eq!(restarted.observe(&ctx)?.readiness, Readiness::Ready);
    report["phase"] = json!("failed");
    report["observed"]["health"] = json!(false);
    fs::write(
        target.directory.join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    let failed = restarted.observe(&ctx)?;
    assert_eq!(failed.readiness, Readiness::Failed);
    assert!(failed.drifted);
    assert!(!restarted.drift_requires_change(&failed));
    ctx.owner = "new-store".into();
    assert!(Edge::new(target.clone())?.observe(&ctx).is_err());

    Ok(())
}

#[test]
fn symlink_substitution_cannot_create_a_lock_in_another_directory() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, ctx) = fixture(root.path())?;
    let mut edge = Edge::new(target.clone())?;
    let observed = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &observed, "approve")?;
    let foreign = root.path().join("foreign");
    private_dir(&foreign)?;
    fs::remove_dir(&target.directory)?;
    symlink(&foreign, &target.directory)?;
    assert!(edge.execute_change(&ctx, &plan).is_err());
    assert_eq!(fs::read_dir(foreign)?.count(), 0);
    Ok(())
}

#[test]
fn promotion_rejects_a_replaced_directory_even_on_reconnect() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, ctx) = fixture(root.path())?;
    let mut edge = Edge::new(target.clone())?;
    let observed = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &observed, "approve")?;
    fs::rename(&target.directory, root.path().join("original"))?;
    private_dir(&target.directory)?;
    assert!(edge.execute_change(&ctx, &plan).is_err());
    assert_eq!(fs::read_dir(&target.directory)?.count(), 0);
    let mut restarted = Edge::new(target.clone())?;
    assert!(restarted.execute_change(&ctx, &plan).is_err());
    assert!(!target.directory.join("assignment.json").exists());
    assert!(!target.directory.join("edge-owner.json").exists());
    Ok(())
}

/// Swap the directory at the last authorization check, after taking the
/// management lock and writing the owner, but before issuing the assignment.
struct SwapDirectory<'a> {
    path: &'a Path,
    original: &'a Path,
}

impl OperationJournal for SwapDirectory<'_> {
    fn checkpoint(&self) -> Option<&OperationCheckpoint> {
        None
    }

    fn guard(&self) -> nickel_plane::Result<()> {
        if self.path.join("edge-owner.json").exists() {
            fs::rename(self.path, self.original)?;
            private_dir(self.path)?;
        }
        Ok(())
    }

    fn commit(
        &mut self,
        _: &Value,
        _: usize,
        _: &Value,
        _: Option<RecoveryReason>,
    ) -> nickel_plane::Result<()> {
        Err(nickel_plane::Error::Invalid("Unexpected checkpoint".into()))
    }
}

#[test]
fn swapping_a_locked_directory_stops_publication_and_permits_recovery() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, mut ctx) = fixture(root.path())?;
    let mut edge = Edge::new(target.clone())?;
    let observed = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &observed, "approve")?;
    let original = root.path().join("old");
    let mut journal = SwapDirectory {
        path: &target.directory,
        original: &original,
    };
    assert!(edge
        .execute_change_with_journal(&ctx, &plan, &mut journal)
        .is_err());
    assert!(original.join("edge-owner.json").is_file());
    assert!(!original.join("assignment.json").exists());
    assert_eq!(fs::read_dir(&target.directory)?.count(), 0);
    fs::remove_dir(&target.directory)?;
    fs::rename(original, &target.directory)?;
    ctx.interrupted = Some(plan.clone());
    let mut restarted = Edge::new(target)?;
    let retry = restarted.observe(&ctx)?;
    assert!(!retry.exists);
    assert_eq!(
        restarted.execute_change(&ctx, &plan)?.inventory,
        plan.payload
    );
    Ok(())
}

#[test]
fn damaged_or_unowned_records_and_unsafe_locks_fail_closed() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, ctx) = fixture(root.path())?;
    let mut edge = Edge::new(target.clone())?;
    let observed = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &observed, "approve")?;
    let path = &target.directory;
    for name in ["edge-owner.json", "assignment.json", "status.json"] {
        let record = path.join(name);
        for bytes in [b"null".to_vec(), b"{}".to_vec(), vec![b' '; 256 * 1024 + 1]] {
            fs::write(&record, bytes)?;
            assert!(edge.observe(&ctx).is_err(), "{name}");
        }
        fs::remove_file(&record)?;
        symlink("absent", &record)?;
        assert!(edge.observe(&ctx).is_err());
        fs::remove_file(record)?;
    }
    let lock = path.join(".updatez-lock");
    symlink("foreign", &lock)?;
    assert!(edge.execute_change(&ctx, &plan).is_err());
    assert!(!path.join("foreign").exists());
    fs::remove_file(&lock)?;
    let held = fs::File::create(&lock)?;
    held.lock()?;
    assert!(edge.execute_change(&ctx, &plan).is_err());
    assert!(!path.join("edge-owner.json").exists());
    drop(held);
    edge.execute_change(&ctx, &plan)?;
    Ok(())
}

#[test]
fn repair_reuses_generation_and_a_new_commit_invalidates_old_health() -> TestResult {
    let root = tempfile::tempdir()?;
    let (target, mut ctx) = fixture(root.path())?;
    let mut edge = Edge::new(target.clone())?;
    let initial = edge.observe(&ctx)?;
    let first = edge.prepare_change(&ctx, &initial, "create")?;
    ctx.inventory = edge.execute_change(&ctx, &first)?.inventory;
    assert_eq!(ctx.inventory["generation"], 1);
    let mut report = ctx.inventory.clone();
    report["phase"] = json!("ready");
    report["observed"] = json!({"health":true,"runningRelease":ctx.inventory["release"]});
    fs::write(
        target.directory.join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    fs::remove_file(target.directory.join("assignment.json"))?;
    let missing = edge.observe(&ctx)?;
    let repair = edge.prepare_change(&ctx, &missing, "repair")?;
    assert_eq!(repair.payload, first.payload);
    assert_eq!(
        edge.execute_change(&ctx, &repair)?.readiness,
        Readiness::Ready
    );
    ctx.artifact["commit"] = json!("b".repeat(64));
    let observed = edge.observe(&ctx)?;
    let next = edge.prepare_change(&ctx, &observed, "update")?;
    assert_eq!(next.payload["generation"], 2);
    let result = edge.execute_change(&ctx, &next)?;
    assert_eq!(result.readiness, Readiness::NotReady);
    ctx.inventory = result.inventory;
    assert!(edge.execute_change(&ctx, &repair).is_err());
    assert_eq!(edge.observe(&ctx)?.inventory, next.payload);
    Ok(())
}

#[test]
fn reconcile_journals_one_assignment_and_tracks_failed_then_healthy_reports() -> TestResult {
    use nickel_plane::{
        composition::{compile, CompileRequest},
        reconcile::{reconcile, Options},
        store::Store,
    };
    let root = tempfile::tempdir()?;
    let (target, _) = fixture(root.path())?;
    let project = root.path().join("project");
    fs::create_dir(&project)?;
    let config = project.join("main.ncl");
    fs::write(
        &config,
        r#"{
        apiVersion="nickel-plane/v1", id="tenant", composition={name="release",version="1"},
        policy={mode="manage"},
        units.service={backend="edge",target="site",configuration={
            tenant="tenant", edge="edge", deployment="service",
            commit="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            release="sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
        }},
    }"#,
    )?;
    let request = CompileRequest {
        config,
        resources: env!("CARGO_MANIFEST_DIR").into(),
        tf_resources: None,
        k8s_resources: None,
        schemas: Default::default(),
        targets: BTreeSet::from(["site".into()]),
    };
    let compiled = compile(&request)?;
    let catalog: Targets = serde_json::from_value(json!({"version":1,"targets":{
        "site":{"backend":"edge","config":target}
    }}))?;
    let mut registry = catalog.registry()?;
    let mut store = Store::open(&root.path().join("store"))?;
    store.submit(&compiled)?;
    let mut cycle = |options| -> TestResult<_> {
        reconcile(&mut store, &compiled, &request, &mut registry, &options)?;
        Ok(store
            .unit("tenant", "service")?
            .ok_or("missing service state")?)
    };
    let planned = cycle(Options {
        prepare: true,
        execute: false,
        ..Default::default()
    })?;
    let change = planned.prepared.ok_or("missing approval")?;
    assert_eq!(fs::read_dir(&target.directory)?.count(), 0);
    let initial = cycle(Options {
        approved_operation: Some(change.operation),
        ..Default::default()
    })?;
    assert!(initial.applied, "{:?}", initial.failure);
    assert_eq!(initial.readiness, Readiness::NotReady);
    let mut report = initial.inventory.clone();
    for (phase, healthy) in [("failed", false), ("ready", true)] {
        report["phase"] = json!(phase);
        report["observed"] =
            json!({"health":healthy,"runningRelease":initial.inventory["release"]});
        fs::write(
            target.directory.join("status.json"),
            serde_json::to_vec(&report)?,
        )?;
        let state = cycle(Options::default())?;
        assert_eq!(state.applied, healthy);
        assert_eq!(state.drifted, !healthy);
        assert_eq!(state.failure.is_some(), !healthy);
        assert_eq!(state.readiness == Readiness::Ready, healthy);
        assert!(state.prepared.is_none());
        assert_eq!(state.inventory, initial.inventory);
    }
    Ok(())
}
