use sc_plugin_api::{PLUGIN_PROTOCOL_VERSION, PluginRequest, PluginResponse};
use serde_json::json;
use std::io::{self, Read};
fn main() {
    let mut bytes = Vec::new();
    if io::stdin().read_to_end(&mut bytes).is_err() {
        std::process::exit(2)
    }
    let request: PluginRequest = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => std::process::exit(3),
    };
    let response = PluginResponse {
        protocol_version: PLUGIN_PROTOCOL_VERSION,
        request_id: request.request_id,
        plugin_id: request.plugin_id,
        success: true,
        payload: json!({"operation":request.operation,"echo":request.payload}),
        diagnostics: vec!["development test plugin".into()],
        error: None,
    };
    println!(
        "{}",
        serde_json::to_string(&response).expect("serialize response")
    );
}
