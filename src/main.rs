use kivo::{Association, FileGrant, FileResolver, Limits, Options, ResourceKind};
use kivo_debugger::{report_with_profile, View};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
    sync::Arc,
};

const HELP: &str = "Kivo Debugger 1.0
Usage: kivo-debugger <definitions|references|imports|composition|validation> [file|-] [options]
  --allow-import DIR   Authorise local imports under DIR (repeatable)
  --allow-schema DIR   Authorise associated schemas under DIR (repeatable)
  --schema FILE        Associate and authorise a .kivo or .json schema
  --mapping PROFILE    Validation profile, native or json-compatible
  --help               Show help
  --version            Show version

Source views do not access external resources. Input defaults to stdin.
Reports are JSON. Exit codes are 0 for success, 1 for processing failure,
and 2 for usage or input errors.";

fn run() -> Result<bool, String> {
    let mut args = env::args().skip(1);
    let command = args.next().ok_or_else(|| HELP.to_owned())?;
    if command == "--help" || command == "-h" {
        println!("{HELP}");
        return Ok(true);
    }
    if command == "--version" {
        println!("kivo-debugger {}", env!("CARGO_PKG_VERSION"));
        return Ok(true);
    }
    let view = match command.as_str() {
        "definitions" => View::Definitions,
        "references" => View::References,
        "imports" => View::Imports,
        "composition" => View::Composition,
        "validation" => View::Validation,
        _ => return Err(format!("unknown command: {command}")),
    };
    let mut input = None;
    let mut grants = Vec::new();
    let mut schemas = Vec::new();
    let mut mapping = "native".to_owned();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(true);
            }
            "--allow-import" | "--allow-schema" => {
                let path = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a path"))?;
                grants.push(FileGrant {
                    kind: if arg == "--allow-import" {
                        ResourceKind::Import
                    } else {
                        ResourceKind::Schema
                    },
                    path: PathBuf::from(path),
                });
            }
            "--schema" => {
                if view != View::Validation {
                    return Err("--schema requires the validation command".into());
                }
                let path = args.next().ok_or("--schema requires a file")?;
                let path = fs::canonicalize(path).map_err(|e| e.to_string())?;
                let format = match path.extension().and_then(|s| s.to_str()) {
                    Some("kivo") => "kivo",
                    Some("json") => "json",
                    _ => return Err("--schema requires a .kivo or .json file".into()),
                };
                grants.push(FileGrant {
                    kind: ResourceKind::Schema,
                    path: path.clone(),
                });
                schemas.push(Association {
                    format: format.into(),
                    location: path.to_string_lossy().into_owned(),
                    native: None,
                    json: None,
                });
            }
            "--mapping" => {
                mapping = args.next().ok_or("--mapping requires a profile")?;
                if view != View::Validation
                    || !matches!(mapping.as_str(), "native" | "json-compatible")
                {
                    return Err(
                        "--mapping requires validation and a native or json-compatible profile"
                            .into(),
                    );
                }
            }
            _ if arg.starts_with('-') && arg != "-" => {
                return Err(format!("unknown option: {arg}"))
            }
            _ => {
                if input.replace(arg).is_some() {
                    return Err("only one input is permitted".into());
                }
            }
        }
    }
    let input = input.as_deref().unwrap_or("-");
    let limit = Limits::default().source_bytes;
    let (identity, reader): (String, Box<dyn Read>) = if input == "-" {
        (String::new(), Box::new(io::stdin()))
    } else {
        let path = fs::canonicalize(input).map_err(|e| e.to_string())?;
        let file = fs::File::open(&path).map_err(|e| e.to_string())?;
        if !file.metadata().map_err(|e| e.to_string())?.is_file() {
            return Err("input must be a regular file".into());
        }
        (path.to_string_lossy().into_owned(), Box::new(file))
    };
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("input exceeds source size limit".into());
    }
    let resolver = if grants.is_empty() {
        None
    } else {
        Some(
            Arc::new(FileResolver::new(grants).map_err(|e| e.to_string())?)
                as Arc<dyn kivo::Resolver>,
        )
    };
    let result = report_with_profile(
        &bytes,
        view,
        Options {
            version: "1.0".into(),
            identity,
            resolver,
        },
        &schemas,
        &mapping,
    );
    println!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    );
    Ok(result["ok"] == true)
}

fn main() {
    let code = match run() {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(e) => {
            eprintln!("{e}");
            2
        }
    };
    std::process::exit(code);
}
