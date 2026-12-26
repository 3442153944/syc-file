//! 资料保存后将服务端确认的变更合并到原始快照。仅旧版服务端返回空数据时重新查询。
use reqwest::multipart::{Form, Part};
use serde_json::{Value, json};
use std::sync::Arc;
use sys_core::client_core::api::{client::{ApiClient, ApiResponse}, routes};
use slint::{Rgba8Pixel, SharedPixelBuffer};

pub struct Photo {
    bytes: Vec<u8>,
    name: String,
}

pub enum Request {
    Load,
    Pick,
    Save(Value, Vec<(&'static str, String)>, Option<Arc<Photo>>),
    Password(String, String),
    Minutes(i32),
}

pub enum Outcome {
    Loaded(Value),
    Preview(Arc<Photo>, SharedPixelBuffer<Rgba8Pixel>),
    Cancelled,
    Saved(Result<Value, String>),
    Password,
    Minutes(i32),
}

fn response(r: ApiResponse<Value>) -> Result<Value, String> {
    if r.is_ok() { Ok(r.data.unwrap_or_default()) } else { Err(r.message) }
}

async fn load(api: &ApiClient) -> Result<Value, String> {
    let data = response(api.post_empty(routes::USER_VERIFY).await?)?;
    let record = data.get("user").unwrap_or(&data);
    if record["username"].as_str().is_none_or(str::is_empty) {
        return Err("服务器未返回账号资料".into());
    }
    Ok(record.clone())
}

async fn pick() -> Result<Outcome, String> {
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("更换头像").add_filter("图片", &["png", "jpg", "jpeg", "gif"])
        .pick_file().await else { return Ok(Outcome::Cancelled) };
    let path = file.path().to_owned();
    tokio::task::spawn_blocking(move || {
        let name = path.file_name().ok_or("无法获取图片名称")?.to_string_lossy().into_owned();
        let bytes = std::fs::read(path).map_err(|_| "无法读取头像图片")?;
        // 预览和上传使用同一份原始文件快照，避免选好图片后文件又被替换。
        let image = crate::avatar::decode(bytes.clone())?;
        let buffer = SharedPixelBuffer::clone_from_slice(image.as_raw(), image.width(), image.height());
        Ok(Outcome::Preview(Arc::new(Photo { bytes, name }), buffer))
    }).await.map_err(|_| "头像预览任务失败")?
}

pub async fn execute(api: &ApiClient, request: Request) -> Result<Outcome, String> {
    match request {
        Request::Load => load(api).await.map(Outcome::Loaded),
        Request::Pick => pick().await,
        Request::Save(mut original, fields, photo) => {
            let mut form = Form::new();
            let mut meta = json!({});
            for (name, value) in fields {
                meta[name] = json!(value);
                form = form.text(name, value);
            }
            if let Some(photo) = photo {
                meta["avatar"] = json!({"bytes":photo.bytes.len()});
                let file = Part::bytes(photo.bytes.clone()).file_name(photo.name.clone());
                form = form.part("avatar", file);
            }
            // 保留提交字段用于核对响应。元数据只含文本和头像字节数，不包含图片内容。
            let changes = response(
                api.post_multipart_with_fields(routes::USER_UPDATE_INFO, form, meta.clone()).await?
            )?;
            if changes.is_null() { return Ok(Outcome::Saved(load(api).await)); }
            if !merge_changes(&mut original, &changes, &meta) {
                return Err("服务器未确认全部修改，请重新打开个人中心核对".into());
            }
            Ok(Outcome::Saved(Ok(original)))
        }
        Request::Password(old, new) => {
            let body = json!({"old_password":old,"new_password":new});
            response(api.post(routes::USER_CHANGE_PASSWORD, &body).await?)?;
            Ok(Outcome::Password)
        }
        Request::Minutes(minutes) => {
            response(api.post("/user/quick-share-settings", &json!({"expire_minutes":minutes})).await?)?;
            Ok(Outcome::Minutes(minutes))
        }
    }
}

fn merge_changes(original: &mut Value, changes: &Value, submitted: &Value) -> bool {
    let Some(fields) = submitted.as_object() else { return false };
    for key in fields.keys() {
        if !matches!(key.as_str(), "username" | "phone" | "email" | "avatar")
            || changes[key.as_str()].as_str().is_none_or(str::is_empty) {
            return false;
        }
    }
    for key in fields.keys() {
        original[key.as_str()] = changes[key.as_str()].clone();
    }
    true
}

#[test]
fn avatar_response_preserves_unedited_fields() {
    let mut original = json!({"username":"user","level":1,"avatar":"old.png"});
    let input = json!({"avatar":{"bytes":1024}});
    assert!(!merge_changes(&mut original, &json!({}), &input));
    let response = json!({"avatar":"/file/static/avatar/new.png","level":3});
    assert!(merge_changes(&mut original, &response, &input));
    assert_eq!(original["avatar"], "/file/static/avatar/new.png");
    assert_eq!(original["level"], 1);
    assert_eq!(original["username"], "user");
}
