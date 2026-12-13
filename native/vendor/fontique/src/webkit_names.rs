// WAFTMAIL: the alternate family names WebKit tries when a `font-family` name matches no font
// (`FontCache::alternateFamilyName` and, on macOS, `FontCache::platformAlternateFamilyName`),
// so that mail written with Windows font names is set in the same fonts as in the WebView reader.
//
// The macOS table maps the Chinese Windows fonts to their Mac counterparts. Measured against
// WKWebView on macOS 27: 微软雅黑 and 黑体 select PingFang SC, 微軟正黑體 and
// "Microsoft JhengHei" PingFang TC, 宋体 and SimSun Songti SC, 微軟新細明體 Songti TC, while
// "Microsoft YaHei", SimHei, NSimSun, PMingLiU, KaiTi and FangSong have no alternate.

/// The name WebKit tries in place of `name` (`None` if it has none).
pub(crate) fn webkit_alternate_family_name(name: &str) -> Option<&'static str> {
    if cfg!(target_vendor = "apple") {
        if let Some(alternate) = mac_alternate(name) {
            return Some(alternate);
        }
    }
    let is = |other: &str| name.eq_ignore_ascii_case(other);
    if is("arial") {
        Some("Helvetica")
    } else if is("helvetica") {
        Some("Arial")
    } else if is("times") {
        Some("Times New Roman")
    } else if is("times new roman") {
        Some("Times")
    } else if is("courier") {
        Some("Courier New")
    } else if is("courier new") {
        Some("Courier")
    } else {
        None
    }
}

fn mac_alternate(name: &str) -> Option<&'static str> {
    const SONGTI_SC: &str = "Songti SC";
    const SONGTI_TC: &str = "Songti TC";
    const HEITI_SC: &str = "PingFang SC";
    const HEITI_TC: &str = "PingFang TC";
    let is = |other: &str| name.eq_ignore_ascii_case(other);
    match name {
        "宋体" => Some(SONGTI_SC),
        "黑体" => Some(HEITI_SC),
        "微软雅黑" => Some(HEITI_SC),
        "微軟正黑體" => Some(HEITI_TC),
        "微軟新細明體" => Some(SONGTI_TC),
        // 宋体 written as a CSS escape that wasn't decoded.
        "\\5b8b\\4f53" | "\\5B8B\\4F53" => Some(SONGTI_SC),
        _ if is("simsun") => Some(SONGTI_SC),
        _ if is("ms mingliu") => Some(SONGTI_TC),
        _ if is("microsoft jhenghei") => Some(HEITI_TC),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::webkit_alternate_family_name as alternate;

    #[test]
    fn latin_pairs_point_at_each_other() {
        assert_eq!(alternate("Arial"), Some("Helvetica"));
        assert_eq!(alternate("HELVETICA"), Some("Arial"));
        assert_eq!(alternate("times new roman"), Some("Times"));
        assert_eq!(alternate("Courier"), Some("Courier New"));
        assert_eq!(alternate("Verdana"), None);
    }

    #[cfg(target_vendor = "apple")]
    #[test]
    fn windows_chinese_fonts_have_mac_counterparts() {
        assert_eq!(alternate("微软雅黑"), Some("PingFang SC"));
        assert_eq!(alternate("宋体"), Some("Songti SC"));
        assert_eq!(alternate("SimSun"), Some("Songti SC"));
        assert_eq!(alternate("Microsoft JhengHei"), Some("PingFang TC"));
        assert_eq!(alternate("微軟新細明體"), Some("Songti TC"));
        // Not in WebKit's table.
        assert_eq!(alternate("Microsoft YaHei"), None);
        assert_eq!(alternate("SimHei"), None);
        assert_eq!(alternate("KaiTi"), None);
    }
}
