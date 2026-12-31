//! Only non-secret, explicitly supported backend settings reach the workspace.
use crate::{require, targets::BackendConfig, Error, Result};
use serde_json::Value;

fn plain(value: &Value) -> bool {
    value.as_str().is_some_and(|s| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_. /".contains(&b))
    })
}

fn endpoint(value: &Value) -> bool {
    let Some(url) = value.as_str() else {
        return false;
    };
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    // Exclude userinfo, escapes in the authority, query credentials, fragments
    // and template introducers. OpenTofu validates the endpoint itself.
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    !authority.is_empty()
        && authority
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b))
        && path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
}

pub(super) fn validate(backend: &BackendConfig) -> Result<()> {
    let fields = backend
        .configuration
        .as_object()
        .ok_or_else(|| Error::Invalid("Backend configuration must be an object".into()))?;
    let valid = match backend.kind.as_str() {
        "http" => {
            require(
                ["address", "lock_address", "unlock_address"]
                    .iter()
                    .all(|key| fields.contains_key(*key)),
                "HTTP state address, lock_address and unlock_address are required",
            )?;
            fields.iter().all(|(key, value)| match key.as_str() {
                "address" | "lock_address" | "unlock_address" => endpoint(value),
                "update_method" | "lock_method" | "unlock_method" => matches!(
                    value.as_str(),
                    Some("POST" | "PUT" | "PATCH" | "DELETE" | "LOCK" | "UNLOCK")
                ),
                "retry_max" | "retry_wait_min" | "retry_wait_max" => value.is_u64(),
                _ => false,
            })
        }
        "s3" => {
            require(
                fields.contains_key("bucket")
                    && fields.contains_key("key")
                    && fields.get("use_lockfile") == Some(&Value::Bool(true)),
                "S3 state bucket/key and use_lockfile=true are required",
            )?;
            fields.iter().all(|(key, value)| match key.as_str() {
                "bucket" | "key" | "region" | "workspace_key_prefix" => plain(value),
                "use_lockfile"
                | "encrypt"
                | "use_path_style"
                | "skip_credentials_validation"
                | "skip_metadata_api_check"
                | "skip_region_validation"
                | "skip_requesting_account_id"
                | "skip_s3_checksum" => value.is_boolean(),
                "endpoints" => value
                    .as_object()
                    .is_some_and(|map| map.len() == 1 && map.get("s3").is_some_and(endpoint)),
                _ => false,
            })
        }
        _ => {
            return Err(Error::Invalid(
                "Execution backend supports s3/http; local state uses the controller workspace"
                    .into(),
            ))
        }
    };
    require(valid, "Unsupported backend setting or value. Supply credentials through the protected credential file")
}
