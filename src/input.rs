use super::*;
impl App {
    pub unsafe fn drag_message(&mut self, m: u32, over: Option<Action>, p: POINT) -> bool {
        if let Some(down) = self.extra.pressed_toggle {
            if GetCapture() != self.h {
                self.extra.pressed_toggle = None;
            } else if m == WM_MOUSEMOVE {
                return true;
            } else {
                self.extra.pressed_toggle = None;
                ReleaseCapture();
                if m == WM_LBUTTONUP {
                    let slop = (5 * self.dpi() / 96) as u32;
                    if self.page == 0
                        && (over == Some(Action::Collapse)
                            || (p.x.abs_diff(down.x) <= slop && p.y.abs_diff(down.y) <= slop))
                    {
                        self.action(Action::Collapse);
                    }
                    return true;
                }
            }
        }
        if m == WM_LBUTTONDOWN {
            self.extra.focus = None;
            if self.page == 0 {
                if p.x < self.side() * self.dpi() / 96 {
                    if let Some(item) = self.items.get_mut(self.selected) {
                        item.remember_focus();
                    }
                    SetFocus(self.h);
                }
                // A moving toggle may travel past the pointer between
                // button down and button up. Keep that click on the rail.
                if over == Some(Action::Collapse) && self.extra.slide.is_some() {
                    SetCapture(self.h);
                    if GetCapture() == self.h {
                        self.extra.pressed_toggle = Some(p);
                        return true;
                    }
                }
                if let Some(Action::Select(i)) = over {
                    if i >= self.items.len() {
                        return true;
                    }
                    self.extra.drag = Some(accounts::Drag {
                        from: i,
                        target: i,
                        start: p,
                        moved: false,
                    });
                    SetCapture(self.h);
                    return true;
                }
            }
        }
        let Some(mut drag) = self.extra.drag else {
            return false;
        };
        if m == WM_RBUTTONUP
            || GetCapture() != self.h
            || self.page != 0
            || drag.from >= self.items.len()
        {
            self.cancel_drag();
            self.refresh();
            return true;
        }
        let d = self.dpi();
        let nav = p.x >= 0 && p.x < self.side() * d / 96;
        if (p.y - drag.start.y).abs() >= 5 * d / 96 || (p.x - drag.start.x).abs() >= 6 * d / 96 {
            drag.moved = true
        }
        if nav {
            if let Some(Action::Select(i)) = over {
                drag.target = i
            } else if drag.moved {
                if let Some((_, i)) = self
                    .hits
                    .iter()
                    .filter_map(|(r, a)| match a {
                        Action::Select(i) => Some(((p.y - (r.top + r.bottom) / 2).abs(), *i)),
                        _ => None,
                    })
                    .min()
                {
                    drag.target = i;
                }
            }
        }
        if m == WM_LBUTTONUP {
            self.cancel_drag();
            if nav && drag.moved {
                self.reorder(drag.from, drag.target)
            } else if over == Some(Action::Select(drag.from)) {
                self.action(Action::Select(drag.from))
            }
            self.refresh();
        } else {
            if drag.moved {
                SetCursor(LoadCursorW(null_mut(), IDC_SIZEALL));
            }
            self.extra.drag = Some(drag);
            self.refresh();
        }
        true
    }
    pub unsafe fn drag_scroll(&mut self) {
        let Some(drag) = self.extra.drag else { return };
        if GetCapture() != self.h {
            self.cancel_drag();
            self.refresh();
            return;
        }
        if !drag.moved {
            return;
        }
        let mut p = zeroed();
        GetCursorPos(&mut p);
        ScreenToClient(self.h, &mut p);
        let d = self.dpi();
        if p.x < 0 || p.x >= self.side() * d / 96 {
            return;
        }
        let mut visible = self.hits.iter().filter_map(|(r, a)| match a {
            Action::Select(_) => Some(r),
            _ => None,
        });
        let Some(first) = visible.next() else { return };
        let last = visible.next_back().unwrap_or(first);
        let length = self
            .items
            .iter()
            .filter(|v| !self.extra.filter || v.unread > 0)
            .count();
        let cap = ui::account_capacity(self.size().1);
        let old = self.scroll;
        if p.y < first.top {
            self.scroll = self.scroll.saturating_sub(1)
        } else if p.y >= last.bottom {
            self.scroll = (self.scroll + 1).min(length.saturating_sub(cap))
        }
        if old != self.scroll {
            self.paint();
            self.drag_message(WM_MOUSEMOVE, None, p);
        }
    }
    pub unsafe fn nav_key(&mut self, k: u32) -> bool {
        if k == VK_ESCAPE as u32 {
            // keyboard focus stays inside the active dialog
            if !self.extra.fly.window.is_null() {
                self.hide_tip();
                return true;
            }
            self.cancel_drag();
            self.extra.focus = None;
            if self.page != 0 {
                self.action(Action::Back)
            } else {
                self.refresh()
            }
            return true;
        }
        if self.page == 5 && GetFocus() == self.extra.edit && k != VK_TAB as u32 {
            return false;
        }
        if matches!(k, 13 | 32) {
            if let Some(a) = self.extra.focus {
                if let Action::Select(i) = a {
                    if i >= self.items.len() {
                        return true;
                    }
                }
                self.action(a);
                if a == Action::Collapse {
                    self.extra.focus = Some(a);
                }
                return true;
            }
            return false;
        }
        if (k == VK_APPS as u32 || k == VK_F10 as u32 && GetKeyState(VK_SHIFT as i32) < 0)
            && self.page == 0
            && self.selected < self.items.len()
        {
            let i = match self.extra.focus {
                Some(Action::Select(i)) => i,
                _ => self.selected,
            };
            self.extra.menu = (
                self.side() - 8,
                76 + 68 * i.saturating_sub(self.scroll) as i32,
            );
            self.action(Action::Menu(i));
            return true;
        }
        if self.page == 2 && matches!(k, 33 | 34) {
            self.scroll_preferences(if k == 33 { -190 } else { 190 });
            return true;
        }
        if matches!(self.page, 1 | 3) && matches!(k, 33 | 34) {
            self.action(if k == 33 { Action::Prev } else { Action::Next });
            return true;
        }
        if !matches!(k, 9 | 38 | 40 | 36 | 35) {
            return false;
        }
        let backwards = k == 38 || k == 9 && GetKeyState(VK_SHIFT as i32) < 0;
        let mut order = Vec::new();
        if self.page == 0 {
            if k == 9 {
                order.push(Action::Collapse)
            }
            for (i, v) in self.items.iter().enumerate() {
                if !self.extra.filter || v.unread > 0 {
                    order.push(Action::Select(i))
                }
            }
            if k == 9 {
                order.extend([Action::Launch, Action::Filter, Action::Settings]);
                if self.items.is_empty() {
                    // Only offer the primary action actually shown. In particular,
                    // a failed or elevated window must not receive a hidden bulk command.
                    for (_, a) in &self.hits {
                        if matches!(
                            a,
                            Action::Bulk
                                | Action::Manage
                                | Action::Platform(_)
                                | Action::CancelLaunch
                                | Action::Refresh
                        ) && !order.contains(a)
                        {
                            order.push(*a);
                        }
                    }
                }
            }
        } else {
            for (r, a) in &self.hits {
                if r.right - r.left > self.dpi() * 395 / 96
                    || matches!(a, Action::Inert | Action::Dismiss)
                    || order.contains(a)
                {
                    continue;
                }
                order.push(*a);
            }
        }
        if order.is_empty() {
            return false;
        }
        if self.page == 5 && GetFocus() == self.extra.edit {
            SetFocus(self.h);
        }
        let current = self
            .extra
            .focus
            .or_else(|| (self.page == 0 && k != 9).then_some(Action::Select(self.selected)));
        let len = order.len();
        let j = match k {
            36 => 0,
            35 => len - 1,
            _ => order
                .iter()
                .position(|a| Some(*a) == current)
                .map(|x| {
                    if backwards {
                        (x + len - 1) % len
                    } else {
                        (x + 1) % len
                    }
                })
                .unwrap_or(if backwards { len - 1 } else { 0 }),
        };
        self.extra.focus = Some(order[j]);
        if let Action::Select(i) = order[j] {
            let pos = self.items[..i]
                .iter()
                .filter(|v| !self.extra.filter || v.unread > 0)
                .count();
            let cap = ui::account_capacity(self.size().1);
            if pos < self.scroll {
                self.scroll = pos
            } else if pos >= self.scroll + cap {
                self.scroll = pos + 1 - cap
            }
        }
        self.refresh();
        true
    }
    pub unsafe fn bulk(&mut self) {
        let mut failures = vec![];
        // Only attach the supported candidates that were actually offered.
        let targets: Vec<_> = self
            .list
            .iter()
            .filter(|c| supported(c.kind))
            .cloned()
            .collect();
        if self.page == 1
            && MessageBoxW(
                self.h,
                w(&format!(
                    "将接入列表中的 {} 个聊天主窗口，其他窗口保持独立。",
                    targets.len()
                ))
                .as_ptr(),
                w("批量接入").as_ptr(),
                MB_OKCANCEL | MB_ICONQUESTION,
            ) != IDOK
        {
            return;
        }
        let selected = self.items.get(self.selected).map(|v| v.c.h);
        for c in targets {
            let size = self.items.len();
            self.choose(c.clone());
            if self.items.len() == size {
                failures.push(format!("{} · {}", c.platform(), self.status))
            }
        }
        self.selected = selected
            .and_then(|h| self.items.iter().position(|v| v.c.h == h))
            .unwrap_or(0);
        self.scroll = self.selected;
        self.reload();
        if let Some(reason) = failures.first() {
            self.status = format!("{} 个窗口未接入，{}", failures.len(), reason);
            self.page = 3;
        }
    }
}
