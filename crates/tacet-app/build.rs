fn main() {
    println!("cargo:rerun-if-changed=../../assets/windows/tacet.rc");
    println!("cargo:rerun-if-changed=../../assets/windows/tacet.ico");

    #[cfg(target_os = "windows")]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            embed_resource::compile("../../assets/windows/tacet.rc", embed_resource::NONE)
                .manifest_optional()
                .expect("failed to compile Windows resource file");
        }
    }
}
