//! 此入口仅在 Android 的 IO 调度器上调用。
use super::*;
use sys_core::client_core::{ClientRuntime, Endpoint};

#[no_mangle]
pub extern "system" fn Java_com_sunyuanling_filesync_core_ClientCoreProvider_nativeAuthenticate(
    mut env: JNIEnv,
    _this: JObject,
    input: JString,
) -> jni::sys::jstring {
    catch_unwind(AssertUnwindSafe(|| {
        let text: String = env.get_string(&input).ok()?.into();
        let v: serde_json::Value = serde_json::from_str(&text).ok()?;
        let root = v["root"].as_str()?;
        let base = v["base"].as_str()?;
        let user = v["username"].as_str()?;
        let device = v["device"].as_str()?;
        let pair = v["pair"].as_bool()?;
        // 多个 Binder 线程共享客户端、数据库连接和 Tokio 执行器。
        type Host = (String, tokio::runtime::Runtime, ClientRuntime);
        static HOST: std::sync::Mutex<Option<Host>> = std::sync::Mutex::new(None);
        let mut host = HOST.lock().ok()?;
        let result = (|| -> Result<serde_json::Value, String> {
            if host.is_none() {
                let executor = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "运行时初始化失败")?;
                let rt = executor
                    .block_on(async { ClientRuntime::start(std::path::Path::new(root)) })?;
                *host = Some((root.to_owned(), executor, rt));
            }
            let (path, executor, rt) = host.as_ref().ok_or("客户端核心不可用")?;
            if path != root {
                return Err("私有目录不匹配".into());
            }
            let ep = Endpoint::new(base)?;
            executor.block_on(rt.authenticate(&ep, user, device, pair, v["confirmed"].as_str()))
        })();
        let data = result.unwrap_or_else(|message| {
            let code = if message == sys_core::client_core::OFFLINE {
                -2
            } else {
                -1
            };
            serde_json::json!({"code":code,"message":message})
        });
        Some(jstring_of(&mut env, &data.to_string()))
    }))
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}
