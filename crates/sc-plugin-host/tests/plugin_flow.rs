use sc_plugin_api::{PLUGIN_PROTOCOL_VERSION, PluginKind, PluginRequest};
use sc_plugin_host::{PluginError, install, invoke, list, load_installed, pack_development};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT: AtomicU64 = AtomicU64::new(1);
fn temp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "sc-plugin-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&p).unwrap();
    p
}
#[test]
fn pack_install_list_invoke_and_verify() {
    let root = temp("flow");
    let package = root.join("package");
    let registry = root.join("registry");
    let exe = env!("CARGO_BIN_EXE_sc-test-plugin");
    let manifest = pack_development(
        exe,
        &package,
        "dev.echo-worker",
        "1.0.0",
        PluginKind::Worker,
    )
    .unwrap();
    assert_eq!(
        pack_development(
            exe,
            &package,
            "dev.echo-worker",
            "1.0.0",
            PluginKind::Worker,
        )
        .unwrap(),
        manifest
    );
    let installed = install(&package, &registry).unwrap();
    assert_eq!(installed.manifest, manifest);
    assert_eq!(install(&package, &registry).unwrap().manifest, manifest);
    assert_eq!(list(&registry).unwrap().len(), 1);
    let request = PluginRequest {
        protocol_version: PLUGIN_PROTOCOL_VERSION,
        request_id: "r1".into(),
        plugin_id: manifest.plugin_id.clone(),
        operation: "execute".into(),
        deadline_monotonic_ms: 100,
        payload: json!({"input":"abc"}),
    };
    let response = invoke(&installed, &request).unwrap();
    assert!(response.success);
    assert_eq!(response.payload["echo"]["input"], "abc");
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn tampered_installed_executable_is_rejected() {
    let root = temp("tamper");
    let package = root.join("package");
    let registry = root.join("registry");
    pack_development(
        env!("CARGO_BIN_EXE_sc-test-plugin"),
        &package,
        "dev.tamper",
        "1",
        PluginKind::Worker,
    )
    .unwrap();
    let installed = install(&package, &registry).unwrap();
    fs::write(installed.executable(), b"tampered").unwrap();
    assert!(matches!(
        load_installed(installed.root),
        Err(PluginError::DigestMismatch)
    ));
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn invocation_timeout_terminates_plugin() {
    let root = temp("timeout");
    let package = root.join("package");
    let registry = root.join("registry");
    pack_development(
        env!("CARGO_BIN_EXE_sc-test-hanging-plugin"),
        &package,
        "dev.hang",
        "1",
        PluginKind::Worker,
    )
    .unwrap();
    let manifest_path = package.join("plugin.json");
    let mut manifest = sc_plugin_host::load_manifest(&manifest_path).unwrap();
    manifest.default_timeout_ms = 30;
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    let installed = install(&package, &registry).unwrap();
    let request = PluginRequest {
        protocol_version: PLUGIN_PROTOCOL_VERSION,
        request_id: "r".into(),
        plugin_id: manifest.plugin_id,
        operation: "execute".into(),
        deadline_monotonic_ms: 100,
        payload: json!({}),
    };
    assert!(matches!(
        invoke(&installed, &request),
        Err(PluginError::Timeout)
    ));
    fs::remove_dir_all(root).unwrap();
}
