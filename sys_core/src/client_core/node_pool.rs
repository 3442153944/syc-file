//! 同步、上传、下载、快传共用的候选入口。此处不发网络请求，实际可用性和后端身份由执行器验证。
use super::{Endpoint, Result};
use crate::upload_planner::PlannerNodeConfig as Node;

const PUBLIC: [(&str, &str, Option<&str>); 3] = [
    ("ddns", "https://ddns.sunyuanling.cn:8443/file", None),
    ("jp", "https://jp.sunyuanling.cn:8443/file", None),
    ("hk", "https://hk.sunyuanling.cn:8443/file", Some("ddns")),
];

/// 主入口始终排在首位。仅精确匹配内置服务的部署才会自动加入公共线路。
/// 备用入口按设置顺序编号，重复地址保留第一次出现的节点及其带宽父链。
pub fn build(base: &str, server_id: &str, backups: &str) -> Result<Vec<Node>> {
    let active = Endpoint::new(base)?.0;
    let configured = Endpoint::new(server_id).ok().map(|v| v.0);
    let public = |s: &str| PUBLIC.iter().any(|(_, url, _)| *url == s);
    let shared = public(&active) && configured.as_deref().is_some_and(public);
    let mut pool = vec![Node {
        id: "active".into(),
        url: active,
        parent: None,
    }];
    if shared {
        let active_id = PUBLIC.iter().find(|(_, url, _)| *url == pool[0].url).map(|n| n.0);
        for (id, url, parent) in PUBLIC {
            if pool[0].url == url {
                continue;
            }
            let parent = parent.map(|key| {
                if Some(key) == active_id {
                    "active".to_owned()
                } else {
                    key.to_owned()
                }
            });
            pool.push(Node {
                id: id.into(),
                url: url.into(),
                parent,
            });
        }
    }
    for (index, raw) in backups
        .lines()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .enumerate()
    {
        if index >= 8 {
            return Err("最多设置 8 个备用入口".into());
        }
        let url = Endpoint::new(raw)?.0;
        if (!shared && public(&url)) || pool.iter().any(|n| n.url == url) {
            continue;
        }
        pool.push(Node {
            id: format!("custom-{index}"),
            url,
            parent: None,
        });
    }
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_parent_maps_to_active() {
        let base = PUBLIC[0].1;
        let nodes = build(
            base,
            base,
            &format!("{base}/\nhttps://EXAMPLE.test/file\nhttps://example.test/file/"),
        )
        .unwrap();
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[0].id, "active");
        assert_eq!(
            nodes
                .iter()
                .find(|n| n.id == "hk")
                .unwrap()
                .parent
                .as_deref(),
            Some("active")
        );
        let jp = build(PUBLIC[1].1, base, "").unwrap();
        assert_eq!(jp[2].parent.as_deref(), Some("ddns"));
    }

    #[test]
    fn private_deployments_do_not_inherit_public_routes() {
        for base in [
            "http://127.0.0.1:8000",
            "https://ddns.sunyuanling.cn:8443/other",
        ] {
            let nodes = build(
                base,
                base,
                &format!("{}\nhttp://192.168.1.2:8888", PUBLIC[1].1),
            )
            .unwrap();
            assert_eq!(nodes.len(), 2);
            assert_eq!(nodes[1].url, "http://192.168.1.2:8888");
            assert_eq!(build(PUBLIC[0].1, base, "").unwrap().len(), 1);
            assert!(build(base, base, "https://name@example.org").is_err());
            assert!(build(base, base, &"https://example.org\n".repeat(9)).is_err());
        }
    }
}
