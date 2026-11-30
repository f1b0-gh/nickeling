#![cfg(feature = "edge")]
use nickel_plane::targets::Targets;
use serde_json::json;

#[test]
fn edge_catalog_pins_a_private_per_deployment_target() -> Result<(), Box<dyn std::error::Error>> {
    let private = tempfile::tempdir()?;
    std::fs::set_permissions(
        private.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    let catalog = json!({"version":1,"targets":{"site":{"backend":"edge","config":{
        "tenant":"gnap-a","edge":"edge-a","deployment":"gnap","directory": private.path()
    }}}});
    let parsed: Result<Targets, _> = serde_json::from_value(catalog);
    assert!(
        parsed.is_ok(),
        "edge is a typed target in the native catalog"
    );
    let targets = parsed?;
    assert!(targets.registry()?.contains_key("site"));
    Ok(())
}
#[test]
fn plan_is_read_only_and_crash_after_publish_recovers_the_same_generation(
) -> Result<(), Box<dyn std::error::Error>> {
    use nickel_plane::{
        adapters::edge::Edge,
        backend::{Backend, Context, Readiness},
        targets::EdgeTarget,
    };
    let tenant = tempfile::tempdir()?;
    std::fs::set_permissions(
        tenant.path(),
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    let target = EdgeTarget {
        tenant: "tenant".into(),
        deployment: "service".into(),
        edge: "edge".into(),
        directory: tenant.path().to_path_buf(),
    };
    let artifact = json!({"tenant":"tenant","deployment":"service","edge":"edge",
        "commit":"a".repeat(40),"release":format!("sha256:{}", "1".repeat(64))});
    let mut ctx = Context {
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
        work: tenant.path().to_path_buf(),
        engine_version: None,
        provider_lock: None,
    };
    let mut edge = Edge::new(target.clone())?;
    let initial = edge.observe(&ctx)?;
    let plan = edge.prepare_change(&ctx, &initial, "op")?;
    assert_eq!(std::fs::read_dir(tenant.path())?.count(), 0);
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
    std::fs::write(
        tenant.path().join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    assert_eq!(restarted.observe(&ctx)?.readiness, Readiness::NotReady);
    report["observed"]["runningRelease"] = report["release"].clone();
    std::fs::write(
        tenant.path().join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    assert_eq!(restarted.observe(&ctx)?.readiness, Readiness::Ready);
    report["phase"] = json!("failed");
    report["observed"]["health"] = json!(false);
    std::fs::write(
        tenant.path().join("status.json"),
        serde_json::to_vec(&report)?,
    )?;
    let failed = restarted.observe(&ctx)?;
    assert_eq!(failed.readiness, Readiness::Failed);
    assert!(failed.drifted);
    assert!(!restarted.drift_requires_change(&failed));
    ctx.owner = "new-store".into();
    assert!(Edge::new(target.clone())?.observe(&ctx).is_err());

    // Replacing the configured directory with a symlink must not create a lock at its destination.
    let fixture = tempfile::tempdir()?;
    let replaced = fixture.path().join("site");
    std::fs::create_dir(&replaced)?;
    std::fs::set_permissions(
        &replaced,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    )?;
    let rebound = EdgeTarget {
        directory: replaced.clone(),
        ..target
    };
    let mut rebound = Edge::new(rebound)?;
    ctx.interrupted = None;
    let observation = rebound.observe(&ctx)?;
    let unissued = rebound.prepare_change(&ctx, &observation, "unissued")?;
    let foreign = fixture.path().join("foreign");
    std::fs::create_dir(&foreign)?;
    std::fs::remove_dir(&replaced)?;
    std::os::unix::fs::symlink(&foreign, &replaced)?;
    assert!(rebound.execute_change(&ctx, &unissued).is_err());
    assert_eq!(std::fs::read_dir(foreign)?.count(), 0);
    Ok(())
}
