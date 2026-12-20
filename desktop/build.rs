fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    // 入口、语言版本及 @ui 别名由构建脚本和编辑器共享。
    slint_build::compile_with_config("slint-project.json", config).expect("编译桌面界面失败");

    // 与旧桌面端共用多尺寸图标；图标变更时让 Cargo 重新生成 Windows 可执行文件资源。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        const ICON: &str = "../web-view/src-tauri/icons/icon.ico";
        println!("cargo:rerun-if-changed={ICON}");
        tauri_winres::WindowsResource::new()
            .set_icon(ICON)
            .compile()
            .expect("嵌入 Windows 应用图标失败");
    }
}
