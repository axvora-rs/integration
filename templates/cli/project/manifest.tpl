[package]
name = {name:?}
version = {package_version}
edition = {edition}
license = {license}
rust-version = {rust_version}

[dependencies]
async-trait = "0.1"
{dependencies}
serde = {{ version = "1", features = ["derive"] }}
serde_json = "1"
tokio = {{ version = "1", features = ["macros", "rt-multi-thread"] }}

[dev-dependencies]
tower = {{ version = "0.5", features = ["util"] }}
