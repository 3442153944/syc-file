use super::{storage::random, ClientRuntime, Endpoint, Event, Result};
use ring::{
    digest::{digest, SHA256},
    signature::{KeyPair, UnparsedPublicKey, ED25519},
};
use serde_json::{json, Value};

fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str().ok_or_else(|| format!("缺少字段 {k}"))
}
fn decode(v: &Value, k: &str, len: usize) -> Result<Vec<u8>> {
    let s = field(v, k)?;
    if s.len() != len * 2 {
        return Err(format!("字段长度异常 {k}"));
    }
    hex::decode(s).map_err(|_| format!("字段无效 {k}"))
}
impl ClientRuntime {
    /// 只有用户主动发起配对时才能登记服务器。
    /// 自动登录遇到陌生服务器或身份变更时必须停止并要求确认。
    pub async fn authenticate(
        &self,
        ep: &Endpoint,
        user: &str,
        device: &str,
        pair: bool,
        confirmed: Option<&str>,
    ) -> Result<Value> {
        if [user, device]
            .iter()
            .any(|v| v.is_empty() || v.chars().any(char::is_control))
        {
            return Err("账户或设备无效".into());
        }
        let key = &self.store.key;
        let public = hex::encode(key.public_key());
        let nonce = hex::encode(random::<32>()?);
        let pin_key = format!("server:{}\n{}", ep.0, user);
        let pin = self.store.get(&pin_key)?;
        if pin.is_none() && !pair && confirmed.is_none() {
            return Err("请先申请配对".into());
        }
        let first = self
            .post(
                ep,
                "pair/challenge",
                &json!({"username":user,"device":device,"public":public,"nonce":nonce,"pair":pair}),
            )
            .await?;
        let data = &first["data"];
        let server = hex::encode(decode(data, "public", 32)?);
        if !pair && confirmed.is_none() && pin.as_ref() != Some(&server) {
            return Err("服务器身份已改变，拒绝自动重新配对".into());
        }
        let ticket = hex::encode(decode(data, "ticket", 32)?);
        let mode = if pair { "pair" } else { "login" };
        let binding = format!("filesync-pair-v1\n{server}\n{public}\n{user}\n{device}");
        let code = hex::encode(&digest(&SHA256, binding.as_bytes()).as_ref()[..6]).to_uppercase();
        if confirmed.is_some_and(|expected| expected != code) {
            return Err("服务器身份或设备已改变，请重新核对配对码".into());
        }
        let msg = format!("{binding}\n{mode}\n{nonce}\n{ticket}");
        let verifier = UnparsedPublicKey::new(&ED25519, decode(data, "public", 32)?);
        let verify = |data: &Value, message: String| -> Result<()> {
            verifier
                .verify(message.as_bytes(), &decode(data, "signature", 64)?)
                .map_err(|_| "服务器签名无效".to_string())
        };
        verify(data, format!("server\n{msg}"))?;
        let signature = hex::encode(key.sign(format!("client\n{msg}").as_bytes()));
        let reply = self
            .post(
                ep,
                "pair/finish",
                &json!({"ticket":ticket,"signature":signature}),
            )
            .await?;
        let data = &reply["data"];
        if reply["code"] == 202 {
            verify(data, format!("pending\n{msg}"))?;
            if !pair || field(data, "code")? != code {
                return Err("配对码不匹配".into());
            }
            let _ = self.events.send(Event::Pending(code));
        } else {
            // 即使已有授权，首次连接该服务器仍需核对身份。
            if pin.as_ref() != Some(&server) && confirmed.is_none() {
                let _ = self.events.send(Event::Pending(code.clone()));
                return Ok(json!({"code":202,"data":{"code":code}}));
            }
            let token = field(data, "token")?;
            verify(data, format!("session\n{msg}\n{token}"))?;
            if data["user"]["username"] != user {
                return Err("登录账户不一致".into());
            }
            if confirmed.is_some() {
                self.store.set(&pin_key, &server)?;
            }
            let _ = self.events.send(Event::Authenticated);
        }
        Ok(reply)
    }
}
