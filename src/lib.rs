use kivo::{
    parse_source, validate, Association, CompositionKind, Diagnostic, Error, Options, Resolver,
    ResourceKind, Snapshot, SymbolKind,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// Views are read-only. Source views never resolve external resources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Definitions,
    References,
    Imports,
    Composition,
    Validation,
}

#[derive(Clone, Debug, Serialize)]
pub struct Access {
    pub from: String,
    pub path: String,
    pub kind: String,
    pub identity: Option<String>,
    pub error: Option<String>,
}

struct TracingResolver {
    delegate: Option<Arc<dyn Resolver>>,
    events: Arc<Mutex<Vec<Access>>>,
}
impl Resolver for TracingResolver {
    fn resolve(&self, from: &str, path: &str, kind: ResourceKind) -> kivo::Result<Snapshot> {
        let result = match &self.delegate {
            Some(resolver) => resolver.resolve(from, path, kind),
            None => Err(Error(vec![Diagnostic {
                code: "KIVO_AUTHORITY".into(),
                phase: "resolve".into(),
                path: vec![],
                message: "resource access denied".into(),
                source: None,
                span: None,
                constraint: None,
                source_format: None,
                target_format: None,
            }])),
        };
        let event = Access {
            from: from.into(),
            path: path.into(),
            kind: match kind {
                ResourceKind::Import => "import",
                ResourceKind::Schema => "schema",
                ResourceKind::Context => "context",
            }
            .into(),
            identity: result.as_ref().ok().map(|s| s.identity.clone()),
            error: result.as_ref().err().map(ToString::to_string),
        };
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(event);
        result
    }
}

fn kind(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Definition => "definition",
        SymbolKind::Property => "property",
        SymbolKind::Attribute => "attribute",
        SymbolKind::Namespace => "namespace",
        SymbolKind::Import => "import",
        SymbolKind::ImportAlias => "import-alias",
    }
}

/// Produce a JSON-compatible report. Offsets are half-open UTF-8 byte offsets.
/// Resolution and validation use only the caller's resolver and associations.
pub fn report(bytes: &[u8], view: View, options: Options, schemas: &[Association]) -> Value {
    report_with_profile(bytes, view, options, schemas, "native")
}

/// As `report`, with an explicit validation mapping profile.
pub fn report_with_profile(
    bytes: &[u8],
    view: View,
    mut options: Options,
    schemas: &[Association],
    profile: &str,
) -> Value {
    let source = match parse_source(bytes) {
        Ok(s) => s,
        Err(e) => return json!({"ok": false, "diagnostics": e.0}),
    };
    if matches!(view, View::Definitions | View::References | View::Imports) {
        let index = source.analysis();
        let symbols: Vec<_> = index
            .symbols
            .iter()
            .enumerate()
            .map(|(id, s)| {
                json!({"id": id, "name": s.name, "kind": kind(s.kind),
                "span": {"start": s.span.start, "end": s.span.end},
                "parent": s.parent, "scope": s.scope, "public": s.public,
                "import": s.import.as_ref().map(|i| json!({"path": i.path, "name": i.name}))})
            })
            .collect();
        return match view {
            View::Definitions => json!({"ok": true, "definitions": symbols}),
            View::Imports => json!({"ok": true, "imports": symbols.iter().filter(|s|
                s["kind"] == "import" || s["kind"] == "import-alias").collect::<Vec<_>>()}),
            View::References => {
                let refs: Vec<_> = index
                    .occurrences
                    .iter()
                    .map(|r| {
                        json!({
                            "span": {"start": r.span.start, "end": r.span.end},
                            "target": r.target, "member": r.member
                        })
                    })
                    .collect();
                json!({"ok": true, "symbols": symbols, "references": refs})
            }
            _ => unreachable!(),
        };
    }
    let events = Arc::new(Mutex::new(Vec::new()));
    let sites: Vec<_> = source.composition_sites().iter().map(|site| json!({
        "kind": match site.kind { CompositionKind::Spread => "spread", CompositionKind::Override => "override" },
        "span": {"start": site.span.start, "end": site.span.end}
    })).collect();
    options.resolver = Some(Arc::new(TracingResolver {
        delegate: options.resolver.take(),
        events: events.clone(),
    }));
    let result = match source.resolve(options) {
        Ok(doc) => {
            if view == View::Validation {
                match validate(&doc, schemas, profile) {
                    Ok(()) => json!({"ok": true, "schemaCount": doc.schemas.len() + schemas.len()}),
                    Err(e) => json!({"ok": false, "diagnostics": e.0}),
                }
            } else {
                json!({"ok": true, "value": doc.root.envelope(),
                    "schemas": doc.schemas.iter().map(|s| json!({"format": s.format, "location": s.location})).collect::<Vec<_>>()})
            }
        }
        Err(e) => json!({"ok": false, "diagnostics": e.0}),
    };
    let mut result = result;
    result["accesses"] = json!(*events.lock().unwrap_or_else(|e| e.into_inner()));
    if view == View::Composition {
        result["sites"] = json!(sites);
    }
    result
}
