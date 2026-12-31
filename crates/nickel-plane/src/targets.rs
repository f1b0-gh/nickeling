use crate::{
    model::{validate_id, BackendKind},
    reconcile::Registry,
    require, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::PathBuf};
mod backend_config;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenTofuTarget {
    /// Retain bounded, potentially sensitive diagnostics privately on command failure.
    #[serde(default)]
    pub private_diagnostics: bool,
    pub binary: PathBuf,
    pub stack: String,
    #[serde(default)]
    pub credentials: Option<PathBuf>,
    #[serde(default)]
    pub backend_config: Option<BackendConfig>,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
    /// Separate deadline for applying a saved plan, including destroy plans.
    #[serde(default = "apply_timeout")]
    pub apply_timeout_seconds: u64,
}
impl OpenTofuTarget {
    pub(crate) fn validate(&self) -> Result<()> {
        validate_id(&self.stack)?;
        require(
            (1..=1800).contains(&self.timeout_seconds),
            "OpenTofu timeout must be 1..1800 seconds",
        )?;
        require(
            (1..=86400).contains(&self.apply_timeout_seconds),
            "OpenTofu apply timeout must be 1..86400 seconds",
        )?;
        if let Some(backend) = &self.backend_config {
            backend_config::validate(backend)?;
        }
        Ok(())
    }
}
fn apply_timeout() -> u64 {
    3600
}
fn timeout() -> u64 {
    120
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackendConfig {
    pub kind: String,
    pub configuration: Value,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KubernetesTarget {
    /// Retain the latest bounded admission field paths in the private unit workspace.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private_diagnostics: bool,
    pub server: String,
    pub namespace: String,
    #[serde(default)]
    pub ca_file: Option<PathBuf>,
    /// Offline proof for an explicitly requested legacy binding upgrade; never TLS roots.
    #[serde(default)]
    pub previous_ca_file: Option<PathBuf>,
    #[serde(default)]
    pub token_file: Option<PathBuf>,
    #[serde(default)]
    pub allow_http_loopback: bool,
}
#[cfg(feature = "edge")]
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeTarget {
    pub tenant: String,
    pub edge: String,
    pub deployment: String,
    pub directory: PathBuf,
}
#[cfg(feature = "edge")]
impl EdgeTarget {
    pub(crate) fn validate(&self) -> Result<()> {
        for id in [&self.tenant, &self.edge, &self.deployment] {
            validate_id(id)?;
        }
        require(
            self.directory.is_absolute()
                && self.directory.to_str().is_some()
                && self.directory.components().all(|c| {
                    matches!(
                        c,
                        std::path::Component::RootDir | std::path::Component::Normal(_)
                    )
                }),
            "Edge assignment directory must be an absolute path without parent traversal",
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(
    tag = "backend",
    content = "config",
    rename_all = "lowercase",
    deny_unknown_fields
)]
pub enum Target {
    #[cfg(feature = "edge")]
    Edge(EdgeTarget),
    OpenTofu(OpenTofuTarget),
    Kubernetes(KubernetesTarget),
}
impl Target {
    pub fn kind(&self) -> BackendKind {
        match self {
            #[cfg(feature = "edge")]
            Self::Edge(_) => BackendKind::Edge,
            Self::OpenTofu(_) => BackendKind::OpenTofu,
            Self::Kubernetes(_) => BackendKind::Kubernetes,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Targets {
    pub version: u32,
    pub targets: BTreeMap<String, Target>,
}
impl Targets {
    pub fn validate(&self) -> Result<()> {
        require(
            self.version == 1 && self.targets.len() <= 64,
            "Unsupported target catalog",
        )?;
        for (name, target) in &self.targets {
            validate_id(name)?;
            #[cfg(feature = "edge")]
            if let Target::Edge(config) = target {
                config.validate()?;
            }
            if let Target::OpenTofu(config) = target {
                config.validate()?;
            }
        }
        Ok(())
    }
    pub fn registry(&self) -> Result<Registry> {
        self.validate()?;
        let mut registry = Registry::new();
        for (name, target) in &self.targets {
            let backend = target.backend()?;
            registry.insert(name.clone(), backend);
        }
        Ok(registry)
    }
}

impl Target {
    /// Enforce immutable operator enrollment before the controller accepts a revision.
    pub fn authorize(&self, instance: &str, id: &str, unit: &crate::model::Unit) -> Result<()> {
        require(
            self.kind() == unit.backend,
            "Target backend differs from unit",
        )?;
        #[cfg(not(feature = "edge"))]
        let _ = (instance, id);
        #[cfg(feature = "edge")]
        if let Self::Edge(config) = self {
            crate::adapters::edge::Release::parse(&unit.configuration)?
                .authorize(config, instance, id)?;
        }
        Ok(())
    }

    fn backend(&self) -> Result<Box<dyn crate::backend::Backend>> {
        match self {
            #[cfg(feature = "edge")]
            Self::Edge(config) => Ok(Box::new(crate::adapters::edge::Edge::new(config.clone())?)),
            Self::OpenTofu(config) => {
                #[cfg(feature = "opentofu")]
                {
                    Ok(Box::new(crate::adapters::opentofu::OpenTofu::new(
                        config.clone(),
                    )?))
                }
                #[cfg(not(feature = "opentofu"))]
                {
                    let _ = config;
                    Err(crate::Error::Unsupported(
                        "OpenTofu feature disabled".into(),
                    ))
                }
            }
            Self::Kubernetes(config) => {
                #[cfg(feature = "kubernetes")]
                {
                    Ok(Box::new(crate::adapters::kubernetes::Kubernetes::connect(
                        config.clone(),
                    )?))
                }
                #[cfg(not(feature = "kubernetes"))]
                {
                    let _ = config;
                    Err(crate::Error::Unsupported(
                        "Kubernetes feature disabled".into(),
                    ))
                }
            }
        }
    }
}
