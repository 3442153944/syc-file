fn main() {
    println!("cargo:rerun-if-changed=slint-project.json");
    println!("cargo:rerun-if-env-changed=FILESYNC_DESKTOP_VERSION");
    let version = std::env::var("FILESYNC_DESKTOP_VERSION")
        .unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_owned());
    let parts: Vec<u16> = version.split('.').map(|part| {
        let n = part.parse::<u16>().expect("版本名必须为 x.y.z");
        assert_eq!(n.to_string(), part, "版本段不允许前导零或符号");
        n
    }).collect();
    assert!(parts.len() == 3 && parts[1] < 100 && parts[2] < 100, "桌面版本不符合发布规则");
    println!("cargo:rustc-env=FILESYNC_DESKTOP_VERSION={version}");
    let config = slint_build::CompilerConfiguration::new()
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    // 入口、语言版本及 @ui 别名由构建脚本和编辑器共享。
    slint_build::compile_with_config("slint-project.json", config).expect("编译桌面界面失败");

    // 与旧桌面端共用多尺寸图标；图标变更时让 Cargo 重新生成 Windows 可执行文件资源。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        const ICON: &str = "../web-view/src-tauri/icons/icon.ico";
        println!("cargo:rerun-if-changed={ICON}");
        println!("cargo:rerun-if-changed=windows.manifest");
        // 主程序的 Debug 和 Release 共用嵌入清单，避免 MSVC 再生成默认的 asInvoker 清单。
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bin=filesync-native=/MANIFEST:NO");
        }
        // 图标组编号与运行时共用一份常量，不依赖库的默认编号。
        const ICON_ID: &str = "1";
        println!("cargo:rustc-env=FILESYNC_ICON_ID={ICON_ID}");
        let number = (u64::from(parts[0]) << 48) | (u64::from(parts[1]) << 32)
            | (u64::from(parts[2]) << 16);
        tauri_winres::WindowsResource::new()
            .set_manifest(include_str!("windows.manifest"))
            .set_version_info(tauri_winres::VersionInfo::FILEVERSION, number)
            .set_version_info(tauri_winres::VersionInfo::PRODUCTVERSION, number)
            .set("FileVersion", &version)
            .set("ProductVersion", &version)
            .set("ProductName", "私有云")
            .set("FileDescription", "私有云文件同步")
            .set("OriginalFilename", "filesync-native.exe")
            .set_icon_with_id(ICON, ICON_ID)
            .compile_for(&["filesync-native"])
            .expect("嵌入 Windows 应用图标失败");
    }
}
