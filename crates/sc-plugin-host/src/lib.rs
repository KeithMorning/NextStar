use sc_plugin_api::{
    Capability, PLUGIN_PROTOCOL_VERSION, PluginKind, PluginManifest, PluginRequest, PluginResponse,
};
use sc_types::{Digest, SCHEMA_VERSION};
use std::{
    collections::BTreeSet,
    error::Error,
    fmt,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Debug)]
pub enum PluginError {
    Io(String),
    Json(String),
    Manifest(String),
    DigestMismatch,
    PackageSymlink,
    AlreadyInstalledConflict,
    NotInstalled,
    RequestMismatch,
    ResponseMismatch,
    Timeout,
    OutputLimit,
    ProcessFailure(String),
}
impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for PluginError {}

#[derive(Clone, Debug)]
pub struct InstalledPlugin {
    pub root: PathBuf,
    pub manifest: PluginManifest,
}
impl InstalledPlugin {
    pub fn executable(&self) -> PathBuf {
        self.root.join(&self.manifest.executable)
    }
}

pub fn load_manifest(path: impl AsRef<Path>) -> Result<PluginManifest, PluginError> {
    let bytes = fs::read(path).map_err(io)?;
    let manifest: PluginManifest = serde_json::from_slice(&bytes).map_err(json)?;
    manifest
        .validate()
        .map_err(|e| PluginError::Manifest(e.to_string()))?;
    Ok(manifest)
}

pub fn install(
    package: impl AsRef<Path>,
    registry: impl AsRef<Path>,
) -> Result<InstalledPlugin, PluginError> {
    let package = package.as_ref();
    let manifest = load_manifest(package.join("plugin.json"))?;
    let source = package.join(&manifest.executable);
    let metadata = fs::symlink_metadata(&source).map_err(io)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(PluginError::PackageSymlink);
    }
    if !manifest
        .executable_digest
        .verify(&fs::read(&source).map_err(io)?)
    {
        return Err(PluginError::DigestMismatch);
    }
    let registry = registry.as_ref();
    fs::create_dir_all(registry).map_err(io)?;
    let destination = registry
        .join(&manifest.plugin_id)
        .join(&manifest.plugin_version);
    if destination.exists() {
        let installed = load_installed(&destination)?;
        return if installed.manifest == manifest {
            Ok(installed)
        } else {
            Err(PluginError::AlreadyInstalledConflict)
        };
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| PluginError::Io(e.to_string()))?
        .as_nanos();
    let staging = registry.join(format!(".install-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&staging).map_err(io)?;
    fs::copy(&source, staging.join(&manifest.executable)).map_err(io)?;
    write_synced(
        &staging.join("plugin.json"),
        &serde_json::to_vec_pretty(&manifest).map_err(json)?,
    )?;
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(io)?
    }
    fs::rename(&staging, &destination).map_err(io)?;
    load_installed(destination)
}

pub fn load_installed(root: impl AsRef<Path>) -> Result<InstalledPlugin, PluginError> {
    let root = root.as_ref().to_path_buf();
    let manifest = load_manifest(root.join("plugin.json"))?;
    let executable = root.join(&manifest.executable);
    if !executable.is_file()
        || !manifest
            .executable_digest
            .verify(&fs::read(&executable).map_err(io)?)
    {
        return Err(PluginError::DigestMismatch);
    }
    Ok(InstalledPlugin { root, manifest })
}

pub fn list(registry: impl AsRef<Path>) -> Result<Vec<InstalledPlugin>, PluginError> {
    let registry = registry.as_ref();
    if !registry.exists() {
        return Ok(Vec::new());
    }
    let mut result = Vec::new();
    for id in fs::read_dir(registry).map_err(io)? {
        let id = id.map_err(io)?;
        if !id.file_type().map_err(io)?.is_dir()
            || id.file_name().to_string_lossy().starts_with('.')
        {
            continue;
        }
        for version in fs::read_dir(id.path()).map_err(io)? {
            let version = version.map_err(io)?;
            if version.file_type().map_err(io)?.is_dir() {
                result.push(load_installed(version.path())?)
            }
        }
    }
    result.sort_by(|a, b| {
        (&a.manifest.plugin_id, &a.manifest.plugin_version)
            .cmp(&(&b.manifest.plugin_id, &b.manifest.plugin_version))
    });
    Ok(result)
}

pub fn invoke(
    plugin: &InstalledPlugin,
    request: &PluginRequest,
) -> Result<PluginResponse, PluginError> {
    if request.protocol_version != PLUGIN_PROTOCOL_VERSION
        || request.plugin_id != plugin.manifest.plugin_id
    {
        return Err(PluginError::RequestMismatch);
    }
    let mut child = Command::new(plugin.executable())
        .args(&plugin.manifest.arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io)?;
    let request_bytes = serde_json::to_vec(request).map_err(json)?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| PluginError::Io("plugin stdin unavailable".into()))?;
        stdin.write_all(&request_bytes).map_err(io)?;
        stdin.write_all(b"\n").map_err(io)?;
    }
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PluginError::Io("plugin stdout unavailable".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| PluginError::Io("plugin stderr unavailable".into()))?;
    let limit = plugin.manifest.max_response_bytes as usize;
    let out_thread = thread::spawn(move || read_bounded(stdout, limit));
    let err_thread = thread::spawn(move || read_bounded(stderr, 64 * 1024));
    let started = Instant::now();
    let timeout = Duration::from_millis(plugin.manifest.default_timeout_ms);
    let status = loop {
        match child.try_wait().map_err(io)? {
            Some(status) => break status,
            None if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err(PluginError::Timeout);
            }
            None => thread::sleep(Duration::from_millis(2)),
        }
    };
    let (stdout, stdout_exceeded) = out_thread
        .join()
        .map_err(|_| PluginError::Io("stdout reader panicked".into()))?
        .map_err(io)?;
    let (stderr, stderr_exceeded) = err_thread
        .join()
        .map_err(|_| PluginError::Io("stderr reader panicked".into()))?
        .map_err(io)?;
    if stdout_exceeded || stderr_exceeded {
        return Err(PluginError::OutputLimit);
    }
    if !status.success() {
        return Err(PluginError::ProcessFailure(
            String::from_utf8_lossy(&stderr).into_owned(),
        ));
    }
    let response: PluginResponse = serde_json::from_slice(&stdout).map_err(json)?;
    if response.protocol_version != PLUGIN_PROTOCOL_VERSION
        || response.plugin_id != request.plugin_id
        || response.request_id != request.request_id
    {
        return Err(PluginError::ResponseMismatch);
    }
    Ok(response)
}

pub fn pack_development(
    executable: impl AsRef<Path>,
    package: impl AsRef<Path>,
    plugin_id: &str,
    plugin_version: &str,
    kind: PluginKind,
) -> Result<PluginManifest, PluginError> {
    let executable = executable.as_ref();
    let package = package.as_ref();
    fs::create_dir_all(package).map_err(io)?;
    let file_name = executable
        .file_name()
        .ok_or_else(|| PluginError::Manifest("executable has no file name".into()))?
        .to_string_lossy()
        .into_owned();
    let bytes = fs::read(executable).map_err(io)?;
    let manifest = PluginManifest {
        schema_version: SCHEMA_VERSION,
        plugin_id: plugin_id.into(),
        plugin_version: plugin_version.into(),
        kind,
        protocol_version: PLUGIN_PROTOCOL_VERSION,
        executable: file_name.clone(),
        executable_digest: Digest::sha256(&bytes),
        arguments: Vec::new(),
        capabilities: default_capabilities(kind),
        default_timeout_ms: 5_000,
        max_response_bytes: 1024 * 1024,
        development_only: true,
    };
    manifest
        .validate()
        .map_err(|e| PluginError::Manifest(e.to_string()))?;
    let manifest_path = package.join("plugin.json");
    if manifest_path.exists() {
        let existing = load_manifest(&manifest_path)?;
        let existing_executable = package.join(&existing.executable);
        return if existing == manifest
            && existing_executable.is_file()
            && existing
                .executable_digest
                .verify(&fs::read(existing_executable).map_err(io)?)
        {
            Ok(existing)
        } else {
            Err(PluginError::AlreadyInstalledConflict)
        };
    }
    fs::copy(executable, package.join(file_name)).map_err(io)?;
    write_synced(
        &manifest_path,
        &serde_json::to_vec_pretty(&manifest).map_err(json)?,
    )?;
    Ok(manifest)
}

fn default_capabilities(kind: PluginKind) -> BTreeSet<Capability> {
    match kind {
        PluginKind::Worker => [Capability::ReadInput, Capability::WriteCandidate]
            .into_iter()
            .collect(),
        PluginKind::Validator => [
            Capability::ReadInput,
            Capability::ReadCandidate,
            Capability::EmitEvidence,
        ]
        .into_iter()
        .collect(),
        PluginKind::Platform => [
            Capability::EmitResourceEnvelope,
            Capability::EmitHealthEvent,
            Capability::EmitTimeQuality,
        ]
        .into_iter()
        .collect(),
        PluginKind::Transport => [Capability::ReadOutbox, Capability::WriteInbox]
            .into_iter()
            .collect(),
        PluginKind::ContactPlanProvider => [Capability::EmitContactPlan].into_iter().collect(),
        PluginKind::SchedulerPolicy => {
            [Capability::ReadPlanningSnapshot, Capability::EmitPlacement]
                .into_iter()
                .collect()
        }
        PluginKind::ObjectStore => [Capability::ReadObject, Capability::WriteImmutableObject]
            .into_iter()
            .collect(),
    }
}
fn read_bounded<R: Read>(mut reader: R, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::with_capacity(limit.min(8192));
    let mut exceeded = false;
    let mut chunk = [0u8; 8192];
    loop {
        let n = reader.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        let remaining = limit.saturating_sub(kept.len());
        let take = n.min(remaining);
        kept.extend_from_slice(&chunk[..take]);
        if take < n {
            exceeded = true
        }
    }
    Ok((kept, exceeded))
}
fn write_synced(path: &Path, bytes: &[u8]) -> Result<(), PluginError> {
    let mut f = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(io)?;
    f.write_all(bytes).map_err(io)?;
    f.sync_all().map_err(io)
}
fn io(e: std::io::Error) -> PluginError {
    PluginError::Io(e.to_string())
}
fn json(e: serde_json::Error) -> PluginError {
    PluginError::Json(e.to_string())
}
