use sc_plugin_api::{PLUGIN_PROTOCOL_VERSION, PluginKind, PluginRequest};
use sc_plugin_host::{install, invoke, list, load_installed, pack_development};
use serde_json::Value;
use std::{env, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str){
 Some("pack") if args.len()==7=>{let kind=parse_kind(&args[2])?;let manifest=pack_development(&args[5],&args[6],&args[3],&args[4],kind)?;println!("{} {} packed at {}",manifest.plugin_id,manifest.plugin_version,args[6]);}
 Some("install") if args.len()==4=>{let plugin=install(&args[2],&args[3])?;println!("{} {} installed",plugin.manifest.plugin_id,plugin.manifest.plugin_version);}
 Some("list") if args.len()==3=>{for plugin in list(&args[2])?{println!("{}\t{}\t{:?}\t{}",plugin.manifest.plugin_id,plugin.manifest.plugin_version,plugin.manifest.kind,plugin.root.display());}}
 Some("doctor") if args.len()==3=>{let plugins=list(&args[2])?;println!("verified {} installed plugin(s)",plugins.len());}
 Some("invoke") if args.len()==8=>{let root=PathBuf::from(&args[2]).join(&args[3]).join(&args[4]);let plugin=load_installed(root)?;let payload:Value=serde_json::from_str(&args[7])?;let request=PluginRequest{protocol_version:PLUGIN_PROTOCOL_VERSION,request_id:"pluginctl-request".into(),plugin_id:args[3].clone(),operation:args[5].clone(),deadline_monotonic_ms:args[6].parse()?,payload};println!("{}",serde_json::to_string_pretty(&invoke(&plugin,&request)?)?);}
 _=>return Err("usage:\n  sc-pluginctl pack KIND ID VERSION EXECUTABLE PACKAGE_DIR\n  sc-pluginctl install PACKAGE_DIR REGISTRY\n  sc-pluginctl list REGISTRY\n  sc-pluginctl doctor REGISTRY\n  sc-pluginctl invoke REGISTRY ID VERSION OPERATION DEADLINE_MS PAYLOAD_JSON".into())}
    Ok(())
}
fn parse_kind(value: &str) -> Result<PluginKind, Box<dyn std::error::Error>> {
    Ok(match value {
        "worker" => PluginKind::Worker,
        "validator" => PluginKind::Validator,
        "platform" => PluginKind::Platform,
        "transport" => PluginKind::Transport,
        "contact-plan" => PluginKind::ContactPlanProvider,
        "scheduler" => PluginKind::SchedulerPolicy,
        "object-store" => PluginKind::ObjectStore,
        _ => return Err(format!("unknown plugin kind: {value}").into()),
    })
}
