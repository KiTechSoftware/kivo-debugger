# Kivo Debugger

The debugger inspects Kivo source and resolved data using the native Rust
library. It is read-only and never executes documents.

## Build

Install Rust 1.96 or newer. From this repository, build and install the
debugger locally.

```sh
cargo build --locked --release
cargo install --locked --path .
```

The executable is also available at `target/release/kivo-debugger`
(`kivo-debugger.exe` on Windows). The `kivo` library is fetched from crates.io.
## Inspect a document

```sh
kivo-debugger definitions app.kivo
kivo-debugger references app.kivo
kivo-debugger imports app.kivo
kivo-debugger composition app.kivo
kivo-debugger validation app.kivo
```

Input defaults to standard input. Use `-` explicitly when useful. Output is
JSON on standard output. Exit codes are 0 for success, 1 for a processing
failure, and 2 for usage or input errors.

## Reports

- **definitions** lists source declarations, including properties, attributes,
  namespaces and imports. Each symbol has an ID, kind, scope and source span.
- **references** lists source occurrences and their target symbol IDs. A null
  target means the source index could not determine a target. An imported
  reference identifies its local alias and the requested member. Source views
  never fetch imports, and do not establish semantic validity.
- **imports** lists local import bindings and their declared paths.
- **composition** resolves the document and reports its native envelope,
  source spread and override sites, and resource access attempts. Sites
  describe source operations, including operations in definitions that may
  remain unused. A spread span identifies the reference head, not its selectors.
- **validation** resolves the document and validates associated schemas. A
  successful report includes the schema count, which can be zero. Diagnostics
  describe resolution or validation failures.

Spans are half-open UTF-8 byte offsets in the input file. Symbol IDs are
local to one report. Source syntax errors produce diagnostics in every view.

## Resource authority

External imports and schemas are denied by default. Grant local access
explicitly, with repeatable options.

```sh
kivo-debugger composition app.kivo --allow-import ./config
kivo-debugger validation app.kivo --allow-import ./config --allow-schema ./schemas
kivo-debugger validation app.kivo --schema ./schemas/app.json
kivo-debugger validation app.kivo --schema ./schemas/app.json --mapping json-compatible
```

`--schema` explicitly associates and authorises a .kivo or .json file.
JSON Schema validation requires `--mapping json-compatible`. The default
mapping is `native`.
Relative imports and document-declared schemas are resolved relative to
the document containing the declaration. Standard input has no file
identity, so use absolute resource paths when reading from stdin.
The native file resolver enforces grants and resource limits. Access reports
include requested paths and resolved identities, so review reports before
sharing them.

## Development

```sh
cargo fmt --all -- --check
cargo test --locked --all-targets
cargo clippy --locked --all-targets -- -D warnings
cargo package --locked
```