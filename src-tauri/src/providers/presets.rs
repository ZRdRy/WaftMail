use crate::models::{
    AuthMethod, AutoconfigResult, ProviderCapabilities, ProviderKind, ProviderPreset,
};

pub fn capabilities_for(provider: &ProviderKind) -> ProviderCapabilities {
    match provider {
        ProviderKind::Gmail => ProviderCapabilities {
            labels: true,
            threading: "native".into(),
            server_search: true,
            drafts: true,
            send_as: true,
            change_stream: "history".into(),
            realtime: "none".into(),
        },
        ProviderKind::Outlook => ProviderCapabilities {
            labels: false,
            threading: "native".into(),
            server_search: true,
            drafts: false,
            send_as: true,
            change_stream: "delta".into(),
            realtime: "none".into(),
        },
        ProviderKind::Demo => ProviderCapabilities {
            labels: true,
            threading: "references".into(),
            server_search: false,
            drafts: true,
            send_as: false,
            change_stream: "demo".into(),
            realtime: "none".into(),
        },
        _ => ProviderCapabilities {
            labels: false,
            threading: "references".into(),
            server_search: true,
            drafts: false,
            send_as: false,
            change_stream: "poll".into(),
            realtime: "idle".into(),
        },
    }
}

pub fn all_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            id: ProviderKind::Gmail,
            name: "Gmail / Google Workspace".into(),
            category: "global".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: super::new_gmail_oauth_enabled(),
            imap_host: "imap.gmail.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.gmail.com".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            needs_imap_id: false,
            auth_hint: "请填写 Google 生成的应用专用密码，切勿填写 Google 账号密码。".into(),
            capabilities: capabilities_for(&ProviderKind::Gmail),
            accent_color: "#EA4335".into(),
        },
        ProviderPreset {
            id: ProviderKind::Outlook,
            name: "Outlook / Microsoft 365".into(),
            category: "global".into(),
            auth_method: AuthMethod::Oauth,
            oauth_configured: crate::mail::oauth::configured_client_id(&ProviderKind::Outlook).is_some(),
            imap_host: "outlook.office365.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.office365.com".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            needs_imap_id: false,
            auth_hint: "通过浏览器登录 Microsoft 账号并授权收发邮件。工作或学校账号的访问权限由组织管理员管理。".into(),
            capabilities: capabilities_for(&ProviderKind::Outlook),
            accent_color: "#0078D4".into(),
        },
        ProviderPreset {
            id: ProviderKind::Icloud,
            name: "iCloud Mail".into(),
            category: "global".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.mail.me.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.mail.me.com".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            needs_imap_id: false,
            auth_hint: "请使用 Apple ID 生成的「App 专用密码」（account.apple.com），而非 Apple 账户主密码。".into(),
            capabilities: capabilities_for(&ProviderKind::Icloud),
            accent_color: "#0090FF".into(),
        },
        ProviderPreset {
            id: ProviderKind::Qq,
            name: "QQ 邮箱 / Foxmail".into(),
            category: "china".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.qq.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.qq.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: true,
            auth_hint: "请在 QQ 邮箱「设置 → 账户 → POP3/IMAP/SMTP」开启服务并填入 16 位授权码（SSL 端口 993 / 465）。".into(),
            capabilities: capabilities_for(&ProviderKind::Qq),
            accent_color: "#12B7F5".into(),
        },
        ProviderPreset {
            id: ProviderKind::Netease163,
            name: "网易 163 邮箱".into(),
            category: "china".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.163.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.163.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: true,
            auth_hint: "请在 163 邮箱开启 IMAP/SMTP 服务并使用客户端授权码；Waft 会自动发送 IMAP ID 避免 Unsafe Login 拦截。".into(),
            capabilities: capabilities_for(&ProviderKind::Netease163),
            accent_color: "#D43C33".into(),
        },
        ProviderPreset {
            id: ProviderKind::Netease126,
            name: "网易 126 / yeah.net".into(),
            category: "china".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.126.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.126.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: true,
            auth_hint: "请在你的 126 或 yeah.net 邮箱中开启 IMAP/SMTP，并使用客户端授权码。".into(),
            capabilities: capabilities_for(&ProviderKind::Netease126),
            accent_color: "#16A34A".into(),
        },
        ProviderPreset {
            id: ProviderKind::Fastmail,
            name: "Fastmail".into(),
            category: "global".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.fastmail.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.fastmail.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "请在 Fastmail「Settings → Privacy & Security → Integrations」创建专用 App Password。".into(),
            capabilities: capabilities_for(&ProviderKind::Fastmail),
            accent_color: "#2F66F5".into(),
        },
        ProviderPreset {
            id: ProviderKind::Yahoo,
            name: "Yahoo Mail".into(),
            category: "global".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.mail.yahoo.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.mail.yahoo.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "请在 Yahoo 账号安全设置中生成 App Password 后登录。".into(),
            capabilities: capabilities_for(&ProviderKind::Yahoo),
            accent_color: "#720E9E".into(),
        },
        ProviderPreset {
            id: ProviderKind::Zoho,
            name: "Zoho Mail".into(),
            category: "global".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.zoho.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.zoho.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "请以 Zoho 账号中显示的服务器配置为准。启用了两步验证时，请使用应用专用密码。".into(),
            capabilities: capabilities_for(&ProviderKind::Zoho),
            accent_color: "#E42527".into(),
        },
        ProviderPreset {
            id: ProviderKind::ExmailQq,
            name: "腾讯企业邮".into(),
            category: "enterprise".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.exmail.qq.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.exmail.qq.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: true,
            auth_hint: "支持企业微信关联的腾讯企业邮；若开启安全登录请使用客户端专用密码。".into(),
            capabilities: capabilities_for(&ProviderKind::ExmailQq),
            accent_color: "#2563EB".into(),
        },
        ProviderPreset {
            id: ProviderKind::AliyunQiye,
            name: "阿里企业邮".into(),
            category: "enterprise".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.qiye.aliyun.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.qiye.aliyun.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "请使用企业邮箱完整地址及三方客户端安全密码。".into(),
            capabilities: capabilities_for(&ProviderKind::AliyunQiye),
            accent_color: "#FF6A00".into(),
        },
        ProviderPreset {
            id: ProviderKind::Feishu,
            name: "飞书邮箱".into(),
            category: "enterprise".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "imap.feishu.cn".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.feishu.cn".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "请在飞书桌面端「邮箱设置 → 第三方客户端登录」生成专用密码。".into(),
            capabilities: capabilities_for(&ProviderKind::Feishu),
            accent_color: "#00D6B9".into(),
        },
        ProviderPreset {
            id: ProviderKind::CustomImap,
            name: "自定义邮箱".into(),
            category: "custom".into(),
            auth_method: AuthMethod::Password,
            oauth_configured: false,
            imap_host: "".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            auth_hint: "输入邮箱地址后点「探测」，Waft 会查找公开配置并实际连接服务器，确认收信和发信地址；也可手动填写主机与端口。".into(),
            capabilities: capabilities_for(&ProviderKind::CustomImap),
            accent_color: "#64748B".into(),
        },
    ]
}

pub(crate) fn match_known_domain(domain: &str) -> Option<AutoconfigResult> {
    if let Some((ih, ip, it, sh, sp, st)) = match domain {
        "sina.com" | "sina.cn" => Some(("imap.sina.com", 993, true, "smtp.sina.com", 465, "tls")),
        "sohu.com" => Some(("imap.sohu.com", 993, true, "smtp.sohu.com", 465, "tls")),
        "139.com" => Some(("imap.139.com", 993, true, "smtp.139.com", 465, "tls")),
        "189.cn" => Some(("imap.189.cn", 993, true, "smtp.189.cn", 465, "tls")),
        "aliyun.com" => Some(("imap.aliyun.com", 993, true, "smtp.aliyun.com", 465, "tls")),
        "aol.com" => Some(("imap.aol.com", 993, true, "smtp.aol.com", 465, "tls")),
        "yeah.net" => Some(("imap.yeah.net", 993, true, "smtp.yeah.net", 465, "tls")),
        _ => None,
    } {
        return Some(AutoconfigResult {
            found: true,
            imap_host: ih.into(),
            imap_port: ip,
            imap_tls: it,
            smtp_host: sh.into(),
            smtp_port: sp,
            smtp_tls: st.into(),
            source: "builtin".into(),
            ..Default::default()
        });
    }

    let presets = all_presets();
    let kind = match domain {
        "gmail.com" | "googlemail.com" => Some(ProviderKind::Gmail),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" => Some(ProviderKind::Outlook),
        "icloud.com" | "me.com" | "mac.com" => Some(ProviderKind::Icloud),
        "qq.com" | "foxmail.com" => Some(ProviderKind::Qq),
        "163.com" => Some(ProviderKind::Netease163),
        "126.com" => Some(ProviderKind::Netease126),
        "fastmail.com" | "fastmail.fm" => Some(ProviderKind::Fastmail),
        "yahoo.com" | "ymail.com" => Some(ProviderKind::Yahoo),
        "zoho.com" | "zohomail.com" => Some(ProviderKind::Zoho),
        _ => None,
    }?;
    let p = presets.into_iter().find(|p| p.id == kind)?;
    Some(AutoconfigResult {
        found: true,
        imap_host: p.imap_host,
        imap_port: p.imap_port,
        imap_tls: p.imap_tls,
        smtp_host: p.smtp_host,
        smtp_port: p.smtp_port,
        smtp_tls: p.smtp_tls,
        source: "builtin".into(),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtin_china_and_global_domains() {
        let qq = match_known_domain("foxmail.com").expect("foxmail preset");
        assert_eq!(qq.imap_host, "imap.qq.com");
        assert_eq!(qq.smtp_port, 465);
        assert_eq!(qq.smtp_tls, "tls");

        let sina = match_known_domain("sina.com").expect("sina preset");
        assert_eq!(sina.imap_host, "imap.sina.com");
        assert_eq!(sina.smtp_port, 465);

        let icloud = match_known_domain("icloud.com").expect("icloud preset");
        assert_eq!(icloud.imap_host, "imap.mail.me.com");
    }

    #[test]
    fn yeah_uses_its_own_servers() {
        let yeah = match_known_domain("yeah.net").expect("yeah.net settings");
        assert_eq!(yeah.imap_host, "imap.yeah.net");
        assert_eq!(yeah.smtp_host, "smtp.yeah.net");
        assert_eq!((yeah.imap_port, yeah.smtp_port), (993, 465));
    }

    #[test]
    fn upgrades_saved_yeah_defaults_without_replacing_custom_servers() {
        let original = crate::models::ServerConfig {
            imap_host: "imap.126.com".into(),
            imap_port: 993,
            imap_tls: true,
            smtp_host: "smtp.126.com".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: true,
            ..Default::default()
        };
        let mut saved = original.clone();
        saved.resolve_mailbox_defaults("owner@YEAH.NET");
        assert_eq!(saved.imap_host, "imap.yeah.net");
        assert_eq!(saved.smtp_host, "smtp.yeah.net");
        let mut custom = original;
        custom.smtp_host = "custom.internal".into();
        custom.resolve_mailbox_defaults("owner@yeah.net");
        assert_eq!(custom.imap_host, "imap.126.com");
        assert_eq!(custom.smtp_host, "custom.internal");
    }
}
