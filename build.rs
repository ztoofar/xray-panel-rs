fn ensure_migrations_lf() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=migrations");
    for entry in std::fs::read_dir("migrations")? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("sql") {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        if std::fs::read(&path)?.contains(&b'\r') {
            return Err(format!(
                "{} contains CR (CRLF) line endings; convert to LF before building so sqlx migration checksums match Linux builds",
                path.display()
            )
            .into());
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    ensure_migrations_lf()?;
    let protoc = protoc_bin_vendored::protoc_bin_path()?;
    std::env::set_var("PROTOC", protoc);
    tonic_build::configure()
        .build_server(false)
        .compile_protos(&["proto/stats.proto", "proto/router.proto"], &["proto"])?;
    println!("cargo:rerun-if-changed=proto/stats.proto");
    println!("cargo:rerun-if-changed=proto/router.proto");
    Ok(())
}
