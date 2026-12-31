//! Shared account artwork. An unsaved edit uses the same crop, color,
//! local image validation and fallback as the rail.
use super::*;

impl App {
    pub(super) unsafe fn account_artwork(
        &self,
        cv: &Canvas<'_>,
        i: usize,
        note: &Value,
        name: &str,
        center: (i32, i32),
    ) {
        let Some(item) = self.items.get(i) else {
            return;
        };
        let kind = note["mode"].as_u64().unwrap_or(0);
        let (x, y) = (center.0 - 20, center.1 - 20);
        let rect = cv.rect(x, y, 40, 40);
        let drawn = match kind {
            0 => avatar::account(cv.dc, &item.avatar, rect),
            2 => note["path"]
                .as_str()
                .is_some_and(|path| self.extra.local_images.draw(cv.dc, path, rect)),
            _ => false,
        };
        if !drawn {
            let color =
                COLORS[note["color"].as_u64().unwrap_or((i + 1) as u64) as usize % COLORS.len()];
            let tag = if kind == 1 && !name.is_empty() {
                name.chars().take(1).collect()
            } else {
                format!("{:02}", self.number(i))
            };
            cv.panel(x, y, 40, 40, 20, color);
            cv.label(&tag, x, y, 40, 40, 15, 0xffffff, true, true);
        }
        cv.panel(
            x + 25,
            y + 24,
            18,
            18,
            9,
            if cv.fg > 0x888888 { cv.side } else { 0xffffff },
        );
        cv.logo(item.c.kind, x + 26, y + 25, 16);
    }

    pub(super) unsafe fn welcome(&self, cv: &mut Canvas<'_>, cx: i32, cy: i32, muted: u32) {
        use Action::*;
        let count = self.list.iter().filter(|c| supported(c.kind)).count();
        let needs_help = self.list.iter().any(|c| {
            supported(c.kind)
                && (self.extra.failed.contains_key(&c.identity())
                    || self.extra.elevated.contains(&c.identity()))
        });
        let retry = self.extra.retry_launch.filter(|_| count == 0);
        let (title, detail) = if let Some((kind, _)) = self.extra.wait {
            (
                format!("正在等待{}主窗口", APPS[kind].0),
                "完成登录并打开聊天主窗口，Strata 会继续接入。",
            )
        } else if needs_help {
            (
                "有窗口需要确认".into(),
                "可在窗口管理中定位窗口、查看权限或重试接入。",
            )
        } else if count > 0 {
            (
                format!("发现 {count} 个可接入窗口"),
                "一起接入，或选择想要管理的账号。",
            )
        } else if let Some(k) = retry {
            (
                format!("未找到{}主窗口", APPS[k].0),
                "请先从托盘打开主窗口，完成登录后重试。",
            )
        } else {
            (
                "接入聊天窗口".into(),
                "打开并登录微信、企业微信或钉钉，集中管理多个账号。",
            )
        };
        for (j, k) in PLATFORMS.into_iter().enumerate() {
            let x = cx - 80 + j as i32 * 56;
            cv.panel(x, cy - 133, 48, 48, 15, cv.side);
            cv.logo(k, x + 10, cy - 123, 28);
        }
        cv.label(&title, cx - 242, cy - 68, 484, 42, 26, cv.fg, true, true);
        cv.label(detail, cx - 248, cy - 21, 496, 30, 14, muted, false, true);
        if self.extra.wait.is_some() {
            cv.btn(CancelLaunch, "取消等待", cx - 69, cy + 36, 138, 40, 0);
        } else if count > 0 {
            if needs_help {
                cv.btn(Manage, "查看窗口", cx - 144, cy + 36, 138, 40, 1);
            } else {
                cv.btn(
                    Bulk,
                    &format!("一键接入 ({count})"),
                    cx - 144,
                    cy + 36,
                    138,
                    40,
                    1,
                );
            }
            cv.btn(Launch, "选择账号", cx + 6, cy + 36, 138, 40, 0);
        } else if let Some(k) = retry {
            cv.btn(Platform(k), "重试接入", cx - 144, cy + 36, 138, 40, 1);
            cv.btn(Launch, "添加账号", cx + 6, cy + 36, 138, 40, 0);
        } else {
            cv.btn(Launch, "＋  添加账号", cx - 69, cy + 36, 138, 40, 1);
            cv.btn(Refresh, "重新查找窗口", cx - 66, cy + 88, 132, 34, 2);
        }
    }
}
