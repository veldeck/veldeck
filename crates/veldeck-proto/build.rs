fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protoc_path = protoc_bin_vendored::protoc_bin_path()?;
    // SAFETY: build scripts run single-threaded before invoking protoc.
    unsafe {
        std::env::set_var("PROTOC", protoc_path);
    }

    prost_build::Config::new().compile_protos(&["proto/veldeck/v1/wire.proto"], &["proto"])?;

    println!("cargo:rerun-if-changed=proto/veldeck/v1/wire.proto");
    Ok(())
}
