fn main() {
    println!("cargo:rerun-if-changed=easynovel.rc");
    println!("cargo:rerun-if-changed=static/logo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile_for("easynovel.rc", ["easynovel"], embed_resource::NONE)
            .manifest_required()
            .expect("embed the EasyNovel icon");
    }
}
