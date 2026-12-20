use super::*;
use sys_core::client_core::sync::SyncHost;

#[no_mangle]
pub extern "system" fn Java_com_sunyuanling_filesync_core_ClientCoreProvider_nativeSync(
    mut env: JNIEnv,
    _this: JObject,
    input: JString,
) -> jni::sys::jstring {
    static HOST: std::sync::OnceLock<std::sync::Mutex<SyncHost>> = std::sync::OnceLock::new();
    catch_unwind(AssertUnwindSafe(|| {
        let text: String = env.get_string(&input).ok()?.into();
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let root = std::path::PathBuf::from(v["root"].as_str()?);
        let mut host = HOST.get_or_init(Default::default).lock().ok()?;
        let data = host
            .command(root, v)
            .unwrap_or_else(|e| serde_json::json!({"error":e}));
        Some(jstring_of(&mut env, &data.to_string()))
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// 传输队列有独立的并发控制，慢速分享接口不能占用同步宿主的互斥锁。
#[no_mangle]
pub extern "system" fn Java_com_sunyuanling_filesync_core_ClientCoreProvider_nativeTransfer(
    mut env: JNIEnv,
    _this: JObject,
    input: JString,
) -> jni::sys::jstring {
    catch_unwind(AssertUnwindSafe(|| {
        let text: String = env.get_string(&input).ok()?.into();
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        let home = std::path::PathBuf::from(value["root"].as_str()?);
        let data = sys_core::client_core::transfer::command(&home, value)
            .unwrap_or_else(|e| serde_json::json!({"error":e}));
        Some(jstring_of(&mut env, &data.to_string()))
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}
