//! Settings keeps its title and actions stationary even on a short work area.
//! Drawing and hit testing use the same clipped, DPI-scaled viewport.
use super::*;

impl App {
    pub(crate) fn preferences_height(&self) -> i32 {
        match self.extra.tab {
            0 => 524,
            1 => 346,
            _ => 440,
        }
    }

    pub(crate) unsafe fn scroll_preferences(&mut self, delta: i32) {
        let limit = (self.preferences_height() - self.panel_box().3).max(0);
        let next = (self.extra.settings_scroll + delta).clamp(0, limit);
        if next != self.extra.settings_scroll {
            self.extra.settings_scroll = next;
            self.hover = None;
            self.extra.focus = None;
            self.hits.clear();
            self.refresh();
        }
    }

    pub(super) unsafe fn paint_preferences(&self, cv: &mut Canvas<'_>, muted: u32) {
        use Action::*;
        let (x, top, _, height) = self.panel_box();
        let l = x + 24;
        let b = top + height;
        let (fg, side, accent, line, soft, dc) =
            (cv.fg, cv.side, cv.accent, cv.line, cv.soft, cv.dc);
        if self.extra.tab == 0 {
            cv.btn(Tab(1), "窗口行为", l + 188, top + 17, 88, 32, 2);
            cv.btn(Tab(2), "关于", l + 280, top + 17, 60, 32, 2);
        } else {
            cv.btn(Tab(0), "返回设置", l + 248, top + 17, 92, 32, 2);
        }

        let first = cv.hits.len();
        let limit = (self.preferences_height() - height).max(0);
        let offset = self.extra.settings_scroll.clamp(0, limit);
        let body = height - 152;
        let clip = cv.rect(x, top + 58, 440, body);
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom);
        let y = top - offset;
        match self.extra.tab {
            0 => {
                cv.text("颜色模式", l, y + 60, 220, 14, fg, true);
                let mode = self.preference("theme").as_u64().unwrap_or(2) % 3;
                for (i, t) in ["跟随系统", "浅色", "深色"].iter().enumerate() {
                    let xx = l + i as i32 * 134;
                    let a = Theme(i as u8);
                    let chosen = mode == i as u64;
                    cv.panel(
                        xx,
                        y + 91,
                        124,
                        34,
                        11,
                        if chosen {
                            accent
                        } else if cv.hover == Some(a) {
                            soft
                        } else {
                            side
                        },
                    );
                    if chosen {
                        cv.panel(xx + 1, y + 92, 122, 32, 10, soft);
                    }
                    cv.label(
                        t,
                        xx,
                        y + 91,
                        124,
                        34,
                        14,
                        if chosen { accent } else { fg },
                        chosen,
                        true,
                    );
                    cv.hit(a, xx, y + 91, 124, 34);
                }
                cv.row(
                    l,
                    y + 139,
                    "展开账号侧栏",
                    "显示备注、平台和窗口状态",
                    Collapse,
                    !self.preference_flag("compact"),
                    muted,
                );
                cv.row(
                    l,
                    y + 198,
                    "未读消息检测",
                    "在本机识别消息角标，显示账号提醒",
                    Unread,
                    self.preference_flag("badge"),
                    muted,
                );
                cv.row(
                    l,
                    y + 257,
                    "开机自动启动",
                    "登录 Windows 后打开 Strata",
                    Startup,
                    self.preference_flag("startup"),
                    muted,
                );
                cv.row(
                    l,
                    y + 316,
                    "启动时自动接入",
                    "打开 Strata 时接入已登录的主窗口",
                    Auto,
                    self.preference_flag("auto"),
                    muted,
                );
                cv.text("显示 / 隐藏快捷键", l, y + 377, 178, 14, fg, true);
                cv.text(
                    if self.extra.record {
                        "退格清除，Esc 取消"
                    } else {
                        "从任意应用呼出或收起"
                    },
                    l,
                    y + 398,
                    174,
                    12,
                    muted,
                    false,
                );
                cv.btn(Hotkey, &self.hot_label(), l + 176, y + 384, 180, 32, 0);
                cv.btn(ClearKey, "×", l + 360, y + 384, 32, 32, 0);
            }
            1 => {
                cv.row(
                    l,
                    y + 68,
                    "防止 Esc 收起聊天窗口",
                    "输入法正在组词时仍可用 Esc 取消",
                    Guard,
                    self.preference_flag("guard"),
                    muted,
                );
                cv.row(
                    l,
                    y + 130,
                    "关闭时收至托盘",
                    "关闭主窗口后保持客户端接入",
                    HideClose,
                    self.preference_flag("hide"),
                    muted,
                );
                cv.row(
                    l,
                    y + 192,
                    "合并托盘图标",
                    "接入后隐藏可恢复的客户端图标",
                    CombineTray,
                    self.preference_flag("combine_tray"),
                    muted,
                );
            }
            _ => {
                let y = y - 42;
                cv.panel(l, y + 116, 392, 82, 14, side);
                let brand = cv.rect(l + 16, y + 137, 40, 40);
                let icon_shown = !self.icon.is_null()
                    && DrawIconEx(
                        dc,
                        brand.left,
                        brand.top,
                        self.icon,
                        brand.right - brand.left,
                        brand.bottom - brand.top,
                        0,
                        null_mut(),
                        DI_NORMAL,
                    ) != 0;
                let start = l + if icon_shown { 68 } else { 16 };
                cv.text(
                    concat!("Strata v", env!("CARGO_PKG_VERSION")),
                    start,
                    y + 133,
                    224,
                    17,
                    fg,
                    true,
                );
                cv.text("Windows x64", start, y + 156, 222, 12, muted, false);
                cv.panel(l + 314, y + 143, 62, 28, 14, soft);
                cv.label("便携版", l + 314, y + 143, 62, 28, 13, accent, true, true);

                let updates = &self.extra.updates;
                if releases::configured() {
                    cv.row(
                        l,
                        y + 206,
                        "自动检查更新",
                        "启动 30 秒后检查，之后每小时检查一次",
                        Updates,
                        self.preference_flag("updates"),
                        muted,
                    );
                    let again = !updates.running() && updates.available();
                    let detail = if updates.message.is_empty() {
                        "检查 Strata 新版本"
                    } else {
                        &updates.message
                    };
                    cv.text(
                        detail,
                        l,
                        y + 269,
                        if again { 192 } else { 286 },
                        13,
                        muted,
                        false,
                    );
                    if again {
                        cv.btn(Recheck, "重新检查", l + 196, y + 267, 90, 30, 4)
                    }
                    cv.btn(Check, updates.label(), l + 292, y + 267, 100, 30, 1);
                    cv.btn(LocalUpdate, "本地升级", l + 292, y + 318, 100, 30, 2);
                    cv.panel(l, y + 309, 392, 1, 0, line);
                } else {
                    cv.text("版本更新", l, y + 218, 260, 14, fg, false);
                    cv.text(
                        "升级文件与 .sha256 校验文件需在同一目录",
                        l,
                        y + 240,
                        286,
                        12,
                        muted,
                        false,
                    );
                    cv.btn(LocalUpdate, "本地升级", l + 292, y + 225, 100, 32, 1);
                    cv.panel(l, y + 282, 392, 1, 0, line);
                    cv.text("设置存储", l, y + 298, 300, 14, fg, false);
                }
                cv.text(
                    "设置仅保存在本机，不含聊天内容。",
                    l,
                    y + 322,
                    284,
                    12,
                    muted,
                    false,
                );
                cv.text(
                    r"%APPDATA%\Strata\settings.json",
                    l,
                    y + 344,
                    390,
                    12,
                    muted,
                    false,
                );
            }
        }
        RestoreDC(dc, saved);
        if limit > 0 {
            for (r, _) in &mut cv.hits[first..] {
                r.top = r.top.max(clip.top);
                r.bottom = r.bottom.min(clip.bottom);
            }
            cv.hits.retain(|(r, _)| r.bottom > r.top);
            let thumb = (body * body / (body + limit)).max(16);
            cv.panel(
                x + 431,
                top + 58 + (body - thumb) * offset / limit,
                3,
                thumb,
                2,
                muted,
            );
        }
        cv.panel(l, b - 66, 392, 1, 0, line);
        cv.btn(Quit, "退出应用", l - 8, b - 54, 88, 34, 3);
        cv.btn(Manage, "窗口管理", l + 88, b - 54, 88, 34, 2);
        if !self.extra.pending_settings.is_empty() {
            cv.btn(Back, "取消", l + 208, b - 54, 80, 34, 0);
            if self.status.is_empty() {
                cv.label(
                    "点击「完成」保存本次修改",
                    l,
                    b - 94,
                    392,
                    24,
                    12,
                    muted,
                    false,
                    true,
                );
            }
        }
        cv.btn(SaveSettings, "完成", l + 300, b - 54, 92, 34, 1);
    }
}
