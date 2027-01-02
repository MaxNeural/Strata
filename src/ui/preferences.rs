//! Settings keeps its title and actions stationary even on a short work area.
//! Drawing and hit testing use the same clipped, DPI-scaled viewport.
use super::*;

const FIXED_TOP: i32 = 58;
const FIXED_BOTTOM: i32 = 94;
const GENERAL_HEIGHT: i32 = 570;

struct Viewport {
    body: i32,
    limit: i32,
    offset: i32,
}
impl Viewport {
    fn new(full: i32, visible: i32, scroll: i32) -> Self {
        let limit = (full - visible).max(0);
        Self {
            body: (visible - FIXED_TOP - FIXED_BOTTOM).max(1),
            limit,
            offset: scroll.clamp(0, limit),
        }
    }
    fn scroll(&self, delta: i32) -> i32 {
        // A keyboard page must not skip a strip of controls on a short
        // display. Start from the visible offset after resizing the dialog.
        self.offset
            .saturating_add(delta.clamp(-self.body, self.body))
            .clamp(0, self.limit)
    }
    fn thumb(&self) -> Option<(i32, i32)> {
        if self.limit == 0 {
            return None;
        }
        let size = (self.body * self.body / (self.body + self.limit))
            .max(16)
            .min(self.body);
        Some(((self.body - size) * self.offset / self.limit, size))
    }
}

impl App {
    pub(crate) fn preferences_height(&self) -> i32 {
        match self.extra.tab {
            0 => GENERAL_HEIGHT,
            1 => 346,
            _ => 440,
        }
    }

    pub(crate) unsafe fn scroll_preferences(&mut self, delta: i32) {
        let next = Viewport::new(
            self.preferences_height(),
            self.panel_box().3,
            self.extra.settings_scroll,
        )
        .scroll(delta);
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
        if self.extra.tab == 2 {
            cv.btn(Tab(0), "返回设置", l + 154, top + 17, 88, 32, 2);
            cv.btn(Tab(1), "窗口行为", l + 252, top + 17, 88, 32, 2);
        } else {
            if self.extra.tab == 0 {
                cv.btn(Tab(1), "窗口行为", l + 188, top + 17, 88, 32, 2);
            } else {
                cv.btn(Tab(0), "返回设置", l + 188, top + 17, 88, 32, 2);
            }
            cv.btn(Tab(2), "关于", l + 280, top + 17, 60, 32, 2);
        }

        let first = cv.hits.len();
        let view = Viewport::new(
            self.preferences_height(),
            height,
            self.extra.settings_scroll,
        );
        let clip = cv.rect(x, top + FIXED_TOP, 440, view.body);
        let saved = SaveDC(dc);
        if saved == 0 {
            return;
        }
        IntersectClipRect(dc, clip.left, clip.top, clip.right, clip.bottom);
        let y = top - view.offset;
        match self.extra.tab {
            0 => {
                cv.text("颜色模式", l, y + 60, 194, 14, fg, true);
                cv.panel(l + 234, y + 61, 158, 24, 12, side);
                cv.label(
                    self.extra.windows_theme.caption(),
                    l + 234,
                    y + 61,
                    158,
                    24,
                    12,
                    muted,
                    false,
                    true,
                );
                let mode = theme::mode(self.preference("theme"));
                for (i, t) in ["跟随系统", "浅色", "深色"].iter().enumerate() {
                    let xx = l + i as i32 * 134;
                    let a = Theme(i as u8);
                    let chosen = mode == i as u8;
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
                    cv.label(
                        t,
                        xx,
                        y + 91,
                        124,
                        34,
                        14,
                        if !chosen {
                            fg
                        } else if self.dark() {
                            0x112b29
                        } else {
                            0xffffff
                        },
                        chosen,
                        true,
                    );
                    cv.hit(a, xx, y + 91, 124, 34);
                }
                let details = if mode == 0 {
                    [
                        "微信、企业微信和钉钉保留各自的外观设置。",
                        "要一起切换，请在支持的客户端中分别开启一次「跟随系统」。",
                    ]
                } else {
                    [
                        "手动选择只改变 Strata 的外观，聊天窗口保持原样。",
                        "要一起切换，请将 Strata 和支持的客户端设为「跟随系统」。",
                    ]
                };
                for (i, text) in details.iter().enumerate() {
                    cv.label(
                        text,
                        l,
                        y + 132 + i as i32 * 19,
                        392,
                        20,
                        12,
                        muted,
                        false,
                        false,
                    );
                }
                for (i, (title, detail, action, enabled)) in [
                    (
                        "展开账号侧栏",
                        "显示备注、平台和窗口状态",
                        Collapse,
                        !self.preference_flag("compact"),
                    ),
                    (
                        "未读消息检测",
                        "在本机识别消息角标，显示账号提醒",
                        Unread,
                        self.preference_flag("badge"),
                    ),
                    (
                        "开机自动启动",
                        "登录 Windows 后打开 Strata",
                        Startup,
                        self.preference_flag("startup"),
                    ),
                    (
                        "启动时自动接入",
                        "打开 Strata 时接入已登录的主窗口",
                        Auto,
                        self.preference_flag("auto"),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let row = y + 183 + i as i32 * 59;
                    if cv.hover == Some(action) {
                        cv.panel(l - 7, row - 2, 406, 52, 10, soft);
                    }
                    cv.row(l, row, title, detail, action, enabled, muted);
                }
                cv.text("显示 / 隐藏快捷键", l, y + 421, 178, 14, fg, true);
                cv.text(
                    if self.extra.record {
                        "退格清除，Esc 取消"
                    } else {
                        "从任意应用呼出或收起"
                    },
                    l,
                    y + 442,
                    174,
                    12,
                    muted,
                    false,
                );
                cv.btn(Hotkey, &self.hot_label(), l + 176, y + 428, 180, 32, 0);
                cv.btn(ClearKey, "×", l + 360, y + 428, 32, 32, 0);
            }
            1 => {
                for (i, (title, detail, action, key)) in [
                    (
                        "防止 Esc 收起聊天窗口",
                        "输入法正在组词时仍可用 Esc 取消",
                        Guard,
                        "guard",
                    ),
                    (
                        "关闭时收至托盘",
                        "关闭主窗口后保持客户端接入",
                        HideClose,
                        "hide",
                    ),
                    (
                        "合并托盘图标",
                        "接入后隐藏可恢复的客户端图标",
                        CombineTray,
                        "combine_tray",
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let row = y + 68 + i as i32 * 62;
                    if cv.hover == Some(action) {
                        cv.panel(l - 7, row - 2, 406, 52, 10, soft);
                    }
                    cv.row(
                        l,
                        row,
                        title,
                        detail,
                        action,
                        self.preference_flag(key),
                        muted,
                    );
                }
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
        if let Some((position, thumb)) = view.thumb() {
            for (r, _) in &mut cv.hits[first..] {
                r.top = r.top.max(clip.top);
                r.bottom = r.bottom.min(clip.bottom);
            }
            cv.hits.retain(|(r, _)| r.bottom > r.top);
            cv.panel(x + 431, top + FIXED_TOP + position, 3, thumb, 2, muted);
        }
        cv.panel(l, b - 66, 392, 1, 0, line);
        cv.btn(Quit, "退出应用", l - 8, b - 54, 88, 34, 3);
        cv.btn(Manage, "窗口管理", l + 88, b - 54, 88, 34, 2);
        if !self.extra.pending_settings.is_empty() {
            cv.btn(Back, "取消", l + 208, b - 54, 80, 34, 0);
            if self.status.is_empty() {
                cv.label(
                    &format!(
                        "已修改 {} 项，点「完成」保存",
                        self.extra.pending_settings.len()
                    ),
                    l,
                    b - FIXED_BOTTOM,
                    392,
                    24,
                    12,
                    accent,
                    false,
                    true,
                );
            }
        }
        cv.btn(SaveSettings, "完成", l + 300, b - 54, 92, 34, 1);
    }
}

#[test]
fn settings_viewport_covers_all_rows_and_tracks_height_changes() {
    for full in [GENERAL_HEIGHT, 346, 440] {
        for visible in [220, 242, 282, 385, full] {
            let mut view = Viewport::new(full, visible, 0);
            assert_eq!(view.offset, 0);
            for _ in 0..10 {
                if view.offset == view.limit {
                    break;
                }
                let next = view.scroll(190);
                assert!(next > view.offset && next <= view.offset + view.body);
                view = Viewport::new(full, visible, next);
            }
            assert_eq!(view.offset, view.limit);
            if let Some((y, height)) = view.thumb() {
                assert!(height >= 16 && y + height == view.body);
            } else {
                assert!(visible >= full);
            }
        }
    }
    // Resize while scrolled to the very end. The first wheel event must
    // still scroll from the actual visible offset.
    let taller = Viewport::new(GENERAL_HEIGHT, 476, GENERAL_HEIGHT - 220);
    assert_eq!(taller.scroll(-56), GENERAL_HEIGHT - 476 - 56);
    assert_eq!(taller.scroll(i32::MIN), 0);
    assert_eq!(taller.scroll(i32::MAX), taller.limit);
}
