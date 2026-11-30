//! Pull-based deployment. The local management service authenticates reports and
//! writes status.json. The durable assignment itself is the agent's retry token.
use crate::{
    backend::{Backend, ChangeSummary, Context, Observation, PreparedChange, Readiness},
    model::{validate_id, BackendKind},
    require,
    targets::EdgeTarget,
    Error, Result,
};
use nickel_util::{files, json};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    os::fd::AsRawFd,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Release {
    tenant: String,
    edge: String,
    deployment: String,
    commit: String,
    release: String,
}

fn hex(s: &str) -> bool {
    s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Release {
    pub(crate) fn parse(value: &Value) -> Result<Self> {
        let release: Self = serde_json::from_value(value.clone())?;
        for id in [&release.tenant, &release.edge, &release.deployment] {
            validate_id(id)?;
        }
        require(
            matches!(release.commit.len(), 40 | 64) && hex(&release.commit),
            "Edge release needs a full Git commit",
        )?;
        require(
            release
                .release
                .strip_prefix("sha256:")
                .is_some_and(|s| s.len() == 64 && hex(s)),
            "Edge release needs an immutable sha256 OCI digest",
        )?;
        Ok(release)
    }

    pub(crate) fn authorize(&self, target: &EdgeTarget, instance: &str, unit: &str) -> Result<()> {
        require(
            self.tenant == target.tenant
                && self.edge == target.edge
                && self.deployment == target.deployment
                && instance == target.tenant
                && unit == target.deployment,
            "Edge release does not match its enrolled target, instance and unit",
        )
    }

    fn assignment(&self, generation: u64) -> Result<Value> {
        let mut assignment = serde_json::to_value(self)?;
        assignment["version"] = json!(1);
        assignment["generation"] = json!(generation);
        Ok(assignment)
    }
}

fn optional_json(path: &Path) -> Result<Value> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(json::parse(&files::read_limited(path, 256 * 1024)?)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(e) => Err(e.into()),
    }
}

pub struct Edge {
    target: EdgeTarget,
}

impl Edge {
    pub fn new(target: EdgeTarget) -> Result<Self> {
        for id in [&target.tenant, &target.edge, &target.deployment] {
            validate_id(id)?;
        }
        let dir = files::open_directory(&target.directory)?;
        require(
            target.directory.is_absolute() && dir.metadata()?.mode() & 0o077 == 0,
            "Edge assignment directory must be private and absolute",
        )?;
        Ok(Self { target })
    }

    fn desired(&self, ctx: &Context) -> Result<Release> {
        let release = Release::parse(&ctx.artifact)?;
        release.authorize(&self.target, &ctx.instance, &ctx.unit_id)?;
        Ok(release)
    }

    fn read(&self, name: &str) -> Result<Value> {
        optional_json(&self.target.directory.join(name))
    }

    fn owner(&self, ctx: &Context) -> Value {
        json!({"owner":ctx.owner,"tenant":self.target.tenant,"edge":self.target.edge,
            "deployment":self.target.deployment})
    }

    fn inspect(&self, ctx: &Context, expected_inventory: &Value) -> Result<Observation> {
        let desired = self.desired(ctx)?;
        let owner = self.read("edge-owner.json")?;
        let current = self.read("assignment.json")?;
        require(
            owner == self.owner(ctx)
                || (owner.is_null() && current.is_null() && expected_inventory.is_null()),
            "Edge target has another owner or has lost its ownership record",
        )?;
        let interrupted = ctx.interrupted.as_ref().map(|p| &p.payload);
        require(
            current.is_null() || &current == expected_inventory || interrupted == Some(&current),
            "Edge assignment differs from journaled ownership",
        )?;
        let inventory = if current.is_null() {
            expected_inventory.clone()
        } else {
            current.clone()
        };
        let matched = !current.is_null()
            && current["commit"] == desired.commit
            && current["release"] == desired.release;
        let mut readiness = Readiness::NotReady;
        let mut reported_drift = false;
        if matched {
            let status = self.read("status.json")?;
            let bound = current.as_object().is_some_and(|fields| {
                fields
                    .iter()
                    .all(|(name, value)| status.get(name) == Some(value))
            });
            if bound {
                let proof = &status["observed"];
                let healthy = proof["runningRelease"] == desired.release && proof["health"] == true;
                match status["phase"].as_str() {
                    Some("ready") if healthy => readiness = Readiness::Ready,
                    Some("failed") => {
                        readiness = Readiness::Failed;
                        reported_drift = true;
                    }
                    Some("drifted" | "ready") => reported_drift = true,
                    _ => {}
                }
            }
        }
        Ok(Observation {
            exists: !current.is_null(),
            drifted: !matched || reported_drift,
            readiness,
            inventory,
            preconditions: json!({"current":current,"published":matched}),
            ..Default::default()
        })
    }
}

impl Backend for Edge {
    fn kind(&self) -> BackendKind {
        BackendKind::Edge
    }

    fn fingerprint(&self) -> Result<String> {
        Ok(files::hash(&serde_json::to_vec(&self.target)?))
    }

    fn state_binding(&self) -> Result<Option<String>> {
        Ok(Some(format!("edge:{}", self.target.directory.display())))
    }

    fn observe(&mut self, ctx: &Context) -> Result<Observation> {
        self.inspect(ctx, &ctx.inventory)
    }

    fn drift_requires_change(&self, observed: &Observation) -> bool {
        // A matching published assignment remains available to the agent for repair.
        // Generating another operation for a drift report would discard the agent's retry key.
        observed.preconditions["published"] != true
    }

    fn prepare_change(
        &mut self,
        ctx: &Context,
        observed: &Observation,
        operation: &str,
    ) -> Result<PreparedChange> {
        let desired = self.desired(ctx)?;
        let previous = &observed.inventory;
        let generation = if previous.is_null() {
            1
        } else {
            let last = previous["generation"]
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| Error::Invalid("Invalid journaled assignment generation".into()))?;
            if previous["commit"] == desired.commit && previous["release"] == desired.release {
                last
            } else {
                last.checked_add(1)
                    .filter(|n| *n <= i64::MAX as u64)
                    .ok_or_else(|| Error::Invalid("Assignment generation exhausted".into()))?
            }
        };
        Ok(PreparedChange {
            operation: operation.into(),
            revision: ctx.revision.clone(),
            artifact_sha256: ctx.artifact_sha256.clone(),
            target_sha256: self.fingerprint()?,
            preconditions: observed.preconditions.clone(),
            payload: desired.assignment(generation)?,
            summary: ChangeSummary {
                creates: usize::from(!observed.exists),
                updates: usize::from(observed.exists),
                ..Default::default()
            },
        })
    }

    fn execute_change(&mut self, ctx: &Context, change: &PreparedChange) -> Result<Observation> {
        let directory = files::open_directory(&self.target.directory)?;
        let lock_path = format!("/proc/self/fd/{}/.updatez-lock", directory.as_raw_fd());
        let guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600)
            .open(lock_path)?;
        let meta = guard.metadata()?;
        require(
            meta.is_file() && meta.nlink() == 1,
            "Invalid management lock file",
        )?;
        guard.lock()?;
        let observed = self.observe(ctx)?;
        let plan = self.prepare_change(ctx, &observed, &change.operation)?;
        require(plan == *change, "Edge promotion precondition changed")?;
        if self.read("edge-owner.json")?.is_null() {
            files::publish_json(
                &self.target.directory.join("edge-owner.json"),
                &self.owner(ctx),
                false,
            )?;
        }
        files::publish_json(
            &self.target.directory.join("assignment.json"),
            &change.payload,
            true,
        )?;
        self.inspect(ctx, &change.payload)
    }
}
