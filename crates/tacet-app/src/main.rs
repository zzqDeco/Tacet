//! Tacet desktop studio entrypoint (GPUI 0.3 + CLI utilities).

fn main() -> anyhow::Result<()> {
    let _platform_factory: fn() -> gpui::Application = gpui_platform::application;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("tacet {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--smoke-test") {
        println!(
            "tacet {} workspace bootstrap smoke-test ok (ir=v{}, format=v{}, protocol=v{}, dialects={}, sp/em={}, audio={}Hz)",
            env!("CARGO_PKG_VERSION"),
            tacet_ir::IR_SCHEMA_VERSION,
            tacet_format::TACET_FORMAT_VERSION,
            tacet_authoring_api::AUTHORING_PROTOCOL_VERSION,
            tacet_dialects::BUILTIN_AUTHORING_MODULES,
            tacet_engraving::STAFF_SPACES_PER_EM,
            tacet_audio::DEFAULT_SAMPLE_RATE,
        );
        return Ok(());
    }
    println!(
        "tacet {} bootstrap binary (run with --version or --smoke-test)",
        env!("CARGO_PKG_VERSION")
    );
    Ok(())
}
