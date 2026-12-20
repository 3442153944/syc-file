//! 与 Web 的 FileTypeIcon.vue 保持一致。优先使用原始目录标志，再按文件名、扩展名匹配。
pub(super) fn kind(name: &str, directory: bool) -> &'static str {
    if directory {
        return "folder";
    }
    let name = name.to_ascii_lowercase();
    match name.as_str() {
        "dockerfile" | "makefile" | "cmakelists" | ".bashrc" | ".profile" | ".zshrc" => return "code",
        "readme" | "license" | "copying" | ".env" | ".gitignore" | ".gitattributes"
        | ".dockerignore" | ".editorconfig" | "hosts" | "crontab" | "fstab" => return "text",
        _ => {}
    }
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return "file";
    };
    if stem.is_empty() {
        return "file";
    }
    match extension {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "svg"
        | "ico" | "avif" | "heic" | "heif" | "raw" => "image",
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "m4v" | "wmv" | "3gp" | "mpg"
        | "mpeg" | "ogv" | "rmvb" | "vob" => "video",
        "mp3" | "flac" | "m4a" | "ogg" | "opus" | "wma" | "wav" | "aac" | "ape" | "mid"
        | "midi" => "audio",
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" | "pages" | "wps" => "word",
        "xls" | "xlsx" | "ods" | "xlsm" | "et" => "excel",
        "csv" | "tsv" => "csv",
        "ppt" | "pptx" | "odp" | "key" | "dps" => "powerpoint",
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "lz"
        | "lz4" | "cab" | "iso" | "img" => "archive",
        "sig" | "asc" | "pgp" | "gpg" => "signature",
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "vue" | "go" | "py" | "rs"
        | "java" | "kt" | "kts" | "c" | "h" | "cpp" | "hpp" | "cs" | "php" | "rb"
        | "swift" | "dart" | "lua" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "bat"
        | "cmd" | "sql" | "html" | "htm" | "css" | "scss" | "sass" | "less" | "json"
        | "jsonc" | "yaml" | "yml" | "toml" | "xml" | "gradle" => "code",
        "txt" | "md" | "markdown" | "log" | "ini" | "cfg" | "conf" | "config"
        | "properties" | "env" | "rst" | "tex" => "text",
        "exe" | "msi" => "windows-app",
        "apk" | "aab" | "dmg" | "pkg" | "deb" | "rpm" | "appimage"
        | "app" | "dll" | "so" | "dylib" => "executable",
        "ttf" | "otf" | "woff" | "woff2" | "eot" => "font",
        "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" | "dbf" => "database",
        "dwg" | "dxf" | "stl" | "obj" | "fbx" | "blend" | "gltf" | "glb" | "3ds"
        | "max" => "model",
        _ => "file",
    }
}

#[cfg(test)]
mod tests {
    use super::kind;

    #[test]
    fn folders_and_special_names_take_precedence() {
        assert_eq!(kind("pictures.jpg", true), "folder");
        assert_eq!(kind("README", false), "text");
        assert_eq!(kind(".gitignore", false), "text");
        assert_eq!(kind(".pdf", false), "file");
        assert_eq!(kind("相册.HEIC", false), "image");
        assert_eq!(kind("安装程序.EXE", false), "windows-app");
        assert_eq!(kind("setup.msi", false), "windows-app");
        assert_eq!(kind("app.exe", true), "folder");
        assert_eq!(kind("backup.tar.gz", false), "archive");
        assert_eq!(kind("unknown", false), "file");
    }
}
