use super::*;
pub unsafe fn class(h: HWND) -> String {
    let mut name = [0u16; 160];
    let len = GetClassNameW(h, name.as_mut_ptr(), name.len() as _);
    String::from_utf16_lossy(&name[..len.max(0) as usize])
}
pub unsafe fn start_time(handle: HANDLE) -> Option<u64> {
    let (mut start, mut exit, mut kernel, mut user) = (zeroed(), zeroed(), zeroed(), zeroed());
    if GetProcessTimes(handle, &mut start, &mut exit, &mut kernel, &mut user) == 0 {
        return None;
    }
    Some((start.dwHighDateTime as u64) << 32 | start.dwLowDateTime as u64)
}
pub unsafe fn process_time(id: u32) -> Option<u64> {
    let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    if p.is_null() {
        return None;
    }
    let time = start_time(p);
    CloseHandle(p);
    time
}
pub unsafe fn normal_size(h: HWND) -> (i32, i32) {
    let mut r: RECT = zeroed();
    let dpi = GetDpiForWindow(h).max(96) as i32;
    if IsIconic(h) != 0 {
        let mut wp: WINDOWPLACEMENT = zeroed();
        wp.length = size_of::<WINDOWPLACEMENT>() as _;
        GetWindowPlacement(h, &mut wp);
        r = wp.rcNormalPosition
    } else {
        GetWindowRect(h, &mut r);
    }
    (
        (r.right - r.left).max(0) * 96 / dpi,
        (r.bottom - r.top).max(0) * 96 / dpi,
    )
}
// A matching executable by itself is insufficient for clients that also own
// document windows, meeting windows, login popups or independent chat windows.
pub fn primary(k: usize, cls: &str, title: &str, (width, height): (i32, i32)) -> bool {
    if k >= 5 {
        return true;
    }
    let c = cls.to_lowercase();
    let t = title.trim().to_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|q| t.contains(q) || c.contains(q));
    if width < 260
        || height < 300
        || has(&[
            "tooltip",
            "toolwindow",
            "shadow",
            "popup",
            "searchresultwindow",
            "wedochost",
            "toast",
            "clipboard",
            "notification",
            "setting",
            "loggedout",
            "login",
            "splash",
            "截图",
            "账号登录",
            "扫码登录",
            "设置中心",
            "文件传输助手",
            "视频会议",
            "正在通话",
            "#32770",
            "systemmessage",
            "tooltips_class32",
            "duimenu",
            "qwindowtool",
        ])
    {
        return false;
    }
    let chrome = c == "chrome_widgetwin_1" || c == "chrome_widgetwin_0";
    let qt = c.contains("qwindowicon") || c.contains("qwindowown") || c == "wechatmainwndforpc";
    let known = |names: &[&str]| {
        names.iter().any(|name| {
            t == *name
                || t.starts_with(&format!("{name} ("))
                || t.starts_with(&format!("{name}（"))
                || t.starts_with(&format!("{name} ["))
                || t.starts_with(&format!("{name} - "))
                || t.starts_with(&format!("{name} | "))
        })
    };
    match k {
        0 => {
            (qt || c == "weixinmainwnd")
                && width >= 460
                && (known(&["微信", "weixin", "wechat"])
                    || t.is_empty()
                    || c == "wechatmainwndforpc")
        }
        3 => {
            // DingTalk may reuse StandardFrame_DingTalk for both the main
            // window and an independent search, sign-in or preferences window.
            // Match complete title segments so a team like “搜索研发组” still works.
            let auxiliary = c.contains("search")
                || t.split(['-', '|', '｜', '–', '—', '·']).any(|s| {
                    matches!(
                        s.trim(),
                        "搜索"
                            | "全局搜索"
                            | "设置"
                            | "偏好设置"
                            | "登录"
                            | "钉钉登录"
                            | "搜索结果"
                            | "search"
                            | "global search"
                            | "preferences"
                            | "sign in"
                            | "log in"
                    )
                });
            width >= 500
                && !auxiliary
                && !has(&[
                    "会议",
                    "文档",
                    "表格",
                    "钉盘",
                    "直播",
                    "meeting",
                    "docwindow",
                    "miniapp",
                    "workbench",
                    "miniframe",
                ])
                && (c.contains("standardframe_ding")
                    || c.contains("dingtalkstandardframe")
                    || c.contains("dingtalkmain")
                    || (chrome || qt || c.starts_with("dingtalk"))
                        && (known(&["钉钉", "dingtalk", "dingding"])
                            || c == "chrome_widgetwin_1" && t.is_empty() && width >= 700))
        }
        4 => {
            width >= 468
                && matches!(
                    c.as_str(),
                    "weworkwindow"
                        | "wxworkmainwindow"
                        | "weworkmainwindow"
                        | "tencent.wxwork.mainwindow"
                )
                && (known(&["企业微信", "wecom", "wxwork", "wework"]) || t.is_empty())
        }
        _ => false,
    }
}
#[test]
fn dingtalk_rejects_secondary_surfaces_even_in_main_frame() {
    for cls in [
        "StandardFrame_DingTalk",
        "DingTalkMainWindow",
        "Chrome_WidgetWin_1",
    ] {
        for title in [
            "钉钉 - 搜索",
            "钉钉 | 设置",
            "DingTalk - Search",
            "钉钉 - 登录",
            "钉钉 - 偏好设置",
            "钉钉 - 全局搜索",
            "DingTalk - Preferences",
            "钉钉 - 会议",
        ] {
            assert!(!primary(3, cls, title, (1190, 835)), "{cls} {title}");
        }
        for title in [
            "钉钉",
            "钉钉 (12)",
            "钉钉 - 研发团队",
            "DingTalk [3]",
            "钉钉 - 搜索研发组",
        ] {
            assert!(primary(3, cls, title, (1190, 835)), "{cls} {title}");
        }
    }
}
#[test]
fn classify_windows() {
    for (k, c, t) in [
        (0, "Qt51514QWindowIcon", "微信"),
        (0, "WeChatMainWndForPC", "WeChat"),
        (3, "StandardFrame_DingTalk", "钉钉"),
        (3, "Chrome_WidgetWin_1", "DingTalk"),
        (4, "WeWorkWindow", "企业微信"),
    ] {
        assert!(primary(k, c, t, (1060, 720)), "{t}");
        assert!(!primary(k, c, t, (245, 230)));
    }
    for (k, c, t) in [
        (1, "Chrome_WidgetWin_1", "QQ"),
        (2, "Chrome_WidgetWin_1", "飞书"),
        (2, "Chrome_WidgetWin_1", "Lark"),
        (0, "Qt51514QWindowIcon", "联系人"),
        (1, "Chrome_WidgetWin_1", "文件传输助手"),
        (2, "Chrome_WidgetWin_1", "飞书 - 视频会议"),
        (2, "Chrome_WidgetWin_1", "表格 - 飞书云文档"),
        (2, "Chrome_WidgetWin_1", "Lark Meetings"),
        (3, "Chrome_WidgetWin_1", "钉钉 - 直播"),
        (3, "Chrome_WidgetWin_0", ""),
        (3, "DuiShadowWnd", "钉钉"),
        (4, "WeWorkWindow", "聊天记录"),
        (4, "Tencent.WXWork.WedocHostWindow", "企业微信"),
    ] {
        assert!(!primary(k, c, t, (1280, 720)), "{t}")
    }
}
