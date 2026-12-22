fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rerun-if-changed=alpha-preview.rc");
    println!("cargo:rerun-if-changed=alpha-preview.manifest");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_ALPHA_PREVIEW_ONLY");

    if std::env::var_os("CARGO_FEATURE_ALPHA_PREVIEW_ONLY").is_some() {
        embed_resource::compile("alpha-preview.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    } else {
        embed_resource::compile("app.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
