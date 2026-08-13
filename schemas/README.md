# Persistent schemas

The canonical executable v1 schema is defined by `sc-types` with explicit `schema_version` fields and Serde JSON encoding for the M0/M1 evidence and journal. JSON is chosen for inspectability in the first slice; a future Protobuf/FlatBuffers encoding must preserve these semantic fields and requires migration tests, not raw Rust/C++ layout persistence.

