use kivo::{Options, Resolver, ResourceKind, Snapshot};
use kivo_debugger::{report, View};
use serde_json::Value;
use std::{
    process::Command,
    sync::{Arc, Mutex},
};

fn options() -> Options {
    Options {
        version: "1.0".into(),
        ..Options::default()
    }
}

struct Memory {
    calls: Mutex<Vec<(String, String, ResourceKind)>>,
}
impl Resolver for Memory {
    fn resolve(&self, from: &str, path: &str, kind: ResourceKind) -> kivo::Result<Snapshot> {
        self.calls
            .lock()
            .unwrap()
            .push((from.into(), path.into(), kind));
        Ok(Snapshot {
            identity: "memory:defaults".into(),
            content: br#"pub define defaults = { port = 80, host = "local" }"#.to_vec(),
        })
    }
}

#[test]
fn source_views_track_scopes_without_fetching() {
    let resolver = Arc::new(Memory {
        calls: Mutex::new(vec![]),
    });
    let opts = Options {
        resolver: Some(resolver.clone()),
        ..options()
    };
    let text = b"import \"defaults\" as d\ndefine d = 42\nvalue = $d:defaults\nlocal = $d\n";
    let defs = report(text, View::Definitions, opts.clone(), &[]);
    assert_eq!(defs["ok"], true);
    let refs = report(text, View::References, opts.clone(), &[]);
    let symbols = refs["symbols"].as_array().unwrap();
    let refs = refs["references"].as_array().unwrap();
    let imported = refs.iter().find(|r| r["member"] == "defaults").unwrap();
    assert_eq!(
        symbols[imported["target"].as_u64().unwrap() as usize]["kind"],
        "import-alias"
    );
    let local = refs.iter().find(|r| r["member"].is_null()).unwrap();
    assert_eq!(
        symbols[local["target"].as_u64().unwrap() as usize]["kind"],
        "definition"
    );
    let imports = report(text, View::Imports, opts, &[]);
    assert_eq!(imports["imports"][0]["import"]["path"], "defaults");
    assert!(resolver.calls.lock().unwrap().is_empty());
}

#[test]
fn composition_uses_native_resolution_and_records_authorised_access() {
    let resolver = Arc::new(Memory {
        calls: Mutex::new(vec![]),
    });
    let opts = Options {
        identity: "memory:root".into(),
        resolver: Some(resolver.clone()),
        ..options()
    };
    let text = b"import \"defaults\" as d\nserver { ...d:defaults, override port = 90 }\n";
    let result = report(text, View::Composition, opts, &[]);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["accesses"][0]["identity"], "memory:defaults");
    assert_eq!(result["sites"][0]["kind"], "spread");
    assert_eq!(result["sites"][1]["kind"], "override");
    assert_eq!(resolver.calls.lock().unwrap()[0].2, ResourceKind::Import);
    let value = &result["value"]["@value"]["@value"][0]["@value"]["@value"];
    assert!(
        value
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["@name"]["local"] == "port" && v["@value"]["@value"] == "90"),
        "{result}"
    );
}

#[test]
fn denied_imports_and_invalid_syntax_are_reported() {
    let result = report(
        b"import \"secret\" as s\nx = $s:x",
        View::Composition,
        options(),
        &[],
    );
    assert_eq!(result["ok"], false);
    assert_eq!(result["diagnostics"][0]["code"], "KIVO_AUTHORITY");
    assert_eq!(result["accesses"][0]["kind"], "import");
    assert!(result["accesses"][0]["error"].is_string());
    for view in [
        View::Definitions,
        View::References,
        View::Imports,
        View::Composition,
        View::Validation,
    ] {
        let result = report(b"x = {", view, options(), &[]);
        assert_eq!(result["ok"], false);
        assert!(result["diagnostics"].is_array());
    }
}

#[test]
fn validation_is_read_only_and_reports_schema_errors() {
    let text = b"schema { type = \"object\", required = [\"port\"] }\nhost = \"local\"";
    let result = report(text, View::Validation, options(), &[]);
    assert_eq!(result["ok"], false, "{result}");
    assert!(!result["diagnostics"].as_array().unwrap().is_empty());
    let composition = report(text, View::Composition, options(), &[]);
    assert_eq!(composition["ok"], true);
    let valid = report(
        b"schema { type = \"object\" }\nx = 1",
        View::Validation,
        options(),
        &[],
    );
    assert_eq!(valid["ok"], true, "{valid}");
    assert_eq!(valid["schemaCount"], 1);
}

#[test]
fn cli_reads_stdin_and_sets_exit_codes() {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_kivo-debugger"))
        .args(["definitions", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"define x = 1\ny = $x")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["definitions"][0]["name"], "x");
    let bad = Command::new(env!("CARGO_BIN_EXE_kivo-debugger"))
        .arg("unknown")
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let ignored_schema = Command::new(env!("CARGO_BIN_EXE_kivo-debugger"))
        .args(["definitions", "--schema", "unused.json"])
        .output()
        .unwrap();
    assert_eq!(ignored_schema.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ignored_schema.stderr).contains("requires the validation"));
}

#[test]
fn file_grants_and_explicit_schemas_are_enforced_without_modifying_input() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let input = root.join("app.kivo");
    let imported = root.join("defaults.kivo");
    let schema = root.join("schema.json");
    let original = b"import \"defaults\" as d\nport = $d:port";
    fs::write(&input, original).unwrap();
    fs::write(&imported, b"pub define port = 80").unwrap();
    fs::write(&schema, br#"{"type":"object","required":["port"]}"#).unwrap();
    let binary = env!("CARGO_BIN_EXE_kivo-debugger");
    let denied = Command::new(binary)
        .arg("composition")
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(denied.status.code(), Some(1));
    let allowed = Command::new(binary)
        .arg("validation")
        .arg(&input)
        .arg("--allow-import")
        .arg(root)
        .arg("--schema")
        .arg(&schema)
        .arg("--mapping")
        .arg("json-compatible")
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&allowed.stdout).unwrap();
    assert!(allowed.status.success(), "{result}");
    assert_eq!(result["schemaCount"], 1);
    assert_eq!(result["accesses"][0]["kind"], "import");
    assert!(result["accesses"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["kind"] == "schema"));
    assert_eq!(fs::read(&input).unwrap(), original);
    assert_eq!(fs::read(&imported).unwrap(), b"pub define port = 80");
}

#[test]
fn declared_schema_access_is_denied_without_a_grant() {
    let result = report(
        b"schema \"private.json\"\nx = 1",
        View::Validation,
        options(),
        &[],
    );
    assert_eq!(result["ok"], false);
    assert_eq!(result["accesses"][0]["kind"], "schema");
    assert_eq!(result["diagnostics"][0]["code"], "KIVO_AUTHORITY");
}

#[test]
fn source_sites_include_nested_array_spreads_and_replacements() {
    let result = report(
        b"define a = [1]\ndefine b = { x = 1 }\nx = [...a]\ny = { ...b, override x = 2 }",
        View::Composition,
        options(),
        &[],
    );
    assert_eq!(result["ok"], true, "{result}");
    let sites = result["sites"].as_array().unwrap();
    assert_eq!(sites.len(), 3);
    assert_eq!(sites[0]["kind"], "spread");
    assert_eq!(sites[1]["kind"], "spread");
    assert_eq!(sites[2]["kind"], "override");
}
