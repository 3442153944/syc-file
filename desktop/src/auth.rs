//! 登录、注册、初始化和重置密码。节点探测不携带任何账号信息，单独由 nodes 管理。
use crate::{AppWindow, Context, avatar, menu};
use serde_json::{Value, json};
use slint::ComponentHandle;
use sys_core::client_core::{
    Endpoint,
    api::{
        client::ApiClient,
        routes,
        user::{api, params::LoginParams},
    },
};

/// 登录和节点配置共用同一地址校验，避免 API 路径重复拼接 /v1。
pub fn base(address: &str) -> Result<&str, String> {
    let address = address.trim().trim_end_matches('/');
    Endpoint::new(address)?;
    Ok(address.strip_suffix("/v1").unwrap_or(address))
}

enum ResultPage {
    LoggedIn(ApiClient, String, Option<String>, menu::Menu),
    Message(String),
}

async fn submit(
    ctx: &Context,
    mode: &str,
    user: &str,
    password: &str,
    extra: &str,
    address: &str,
) -> Result<ResultPage, String> {
    let server = base(address)?;
    let user = user.trim();
    if user.is_empty() || password.is_empty() {
        return Err("请输入用户名和密码".into());
    }
    let device = ctx.device_id();
    let anonymous = ApiClient::new(server, "", &device);
    if mode == "登录" {
        let r = api::login(
            &anonymous,
            LoginParams {
                username: user.into(),
                password: password.into(),
                device_id: device.clone(),
            },
        )
        .await?;
        if !r.is_ok() {
            return Err(r.message);
        }
        let info = r
            .data
            .filter(|d| !d.token.is_empty())
            .ok_or("登录响应无效")?;
        let client = ApiClient::new(server, &info.token, &device);
        // 先取得当前用户的菜单再发布会话，防止出现已登录却没有入口的空白窗口。
        let menus = menu::fetch(&client).await?;
        return Ok(ResultPage::LoggedIn(
            client,
            info.user.username,
            info.user.avatar,
            menus,
        ));
    }
    let (route, body) = match mode {
        "注册" => (
            routes::USER_REGISTER,
            json!({"username":user,"password":password,"email":extra}),
        ),
        "重置密码" if !extra.is_empty() => (
            routes::USER_RESET_PASSWORD,
            json!({"username":user,"old_password":extra,"new_password":password}),
        ),
        "初始化" if !extra.is_empty() => (
            "/system/init",
            json!({"username":user,"password":password,"setup_code":extra,"allow_register":false}),
        ),
        _ => return Err("请填写完整信息".into()),
    };
    let response = anonymous.post::<Value, _>(route, &body).await?;
    if !response.is_ok() {
        return Err(response.message);
    }
    Ok(ResultPage::Message(format!("{mode}成功，请登录")))
}
pub fn install(ui: &AppWindow, ctx: Context) {
    let weak = ui.as_weak();
    ui.on_submit(move |mode, user, password, extra, address| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_busy() {
            return;
        }
        ui.set_busy(true);
        ui.set_notice("".into());
        let weak = weak.clone();
        let current = ctx.clone();
        let (mode, user, password, extra, address) = (
            mode.to_string(),
            user.to_string(),
            password.to_string(),
            extra.to_string(),
            address.to_string(),
        );
        // Slint 控件只能在界面线程访问。后台任务只持有本次提交的快照和窗口弱引用。
        ctx.handle.spawn(async move {
            let result = submit(&current, &mode, &user, &password, &extra, &address).await;
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_busy(false);
                match result {
                    Ok(ResultPage::LoggedIn(api, user, picture, menus)) => {
                        current.login(api, user.clone());
                        ui.set_initials(
                            user.chars()
                                .take(1)
                                .collect::<String>()
                                .to_uppercase()
                                .into(),
                        );
                        ui.set_username(user.into());
                        avatar::load(&ui, &current, picture);
                        menus.show(&ui);
                    }
                    Ok(ResultPage::Message(m)) => {
                        ui.set_mode("登录".into());
                        ui.set_notice(m.into());
                    }
                    Err(e) => ui.set_notice(e.into()),
                }
            });
        });
    });
}
