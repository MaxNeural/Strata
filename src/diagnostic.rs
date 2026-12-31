//! Exercise the packaged, GUI-subsystem binary without touching user settings,
//! installing a tray icon, reserving hotkeys, scanning clients or going online.
use super::*;
unsafe fn check(app: &mut App) -> i32 {
    use Action::*;
    let mut msg: MSG = zeroed();
    let (taskbar, button) = shell_messages();
    if taskbar == 0 || button == 0 || button == taskbar {
        return 11;
    }
    for code in [taskbar, button] {
        SendMessageW(app.h, code, 0, 0);
        if PeekMessageW(&mut msg, app.h, SHELL_CHANGE, SHELL_CHANGE, PM_REMOVE) == 0
            || msg.wParam != code as usize
        {
            return 12;
        }
    }
    app.sync_extra();
    if !app.graphics_ready() {
        return 13;
    }
    let painted = |a: &App, act: Action| {
        a.hits.iter().any(|(r, v)| {
            *v == act && r.left >= 0 && r.top >= 0 && r.right > r.left && r.bottom > r.top
        })
    };
    app.paint();
    if ![Launch, Collapse, Settings, Min, Max, Close]
        .iter()
        .all(|v| painted(app, *v))
    {
        return 14;
    }
    app.action(Settings);
    app.paint();
    if ![
        Theme(0),
        Theme(1),
        Theme(2),
        Tab(1),
        Tab(2),
        Quit,
        Startup,
        Collapse,
        Unread,
        Hotkey,
        ClearKey,
        Auto,
        Manage,
    ]
    .iter()
    .all(|v| painted(app, *v))
    {
        return 15;
    }
    app.action(Tab(1));
    app.paint();
    if ![Tab(0), Guard, HideClose, CombineTray]
        .iter()
        .all(|v| painted(app, *v))
    {
        return 16;
    }
    app.action(Tab(2));
    app.paint();
    if !painted(app, LocalUpdate)
        || painted(app, Updates) != releases::configured()
        || painted(app, Check) != releases::configured()
        || painted(app, Recheck)
        || app.extra.updates.available()
    {
        return 17;
    }
    app.action(Back);
    app.cfg["theme"] = json!(1);
    app.cfg["compact"] = json!(true);
    app.paint();
    if app.side() != 88 || app.dark() {
        return 18;
    }
    // Populate the empty dialog directly, avoiding client enumeration.
    app.page = 3;
    app.paint();
    if !PLATFORMS.into_iter().all(|i| painted(app, Platform(i)))
        || [1, 2].into_iter().any(|i| painted(app, Platform(i)))
        || !painted(app, Refresh)
    {
        return 19;
    }
    app.page = 1;
    app.paint();
    if !painted(app, Launch) || !painted(app, Back) {
        return 20;
    }
    PostMessageW(app.h, WM_CLOSE, 0, 0);
    if GetMessageW(&mut msg, app.h, WM_CLOSE, WM_CLOSE) <= 0 {
        return 21;
    }
    DispatchMessageW(&msg);
    while PeekMessageW(&mut msg, app.h, EVENT, EVENT, PM_REMOVE) != 0 {
        if msg.wParam == WM_CLOSE as usize {
            return 0;
        }
    }
    22
}
pub(crate) unsafe fn step(mut app: Box<App>, input: &[(u32, WPARAM, LPARAM)]) -> Box<App> {
    const END: u32 = WM_APP + 97;
    for &(m, a, b) in input {
        PostMessageW(app.h, m, a, b);
    }
    if PostMessageW(app.h, END, 0, 0) == 0 {
        return app;
    }
    app = dispatch_messages(app, |m| m.message != END);
    app.paint();
    app
}
pub(crate) fn click(app: &App, action: Action) -> Option<[(u32, usize, isize); 2]> {
    let (r, _) = app.hits.iter().rev().find(|(_, a)| *a == action)?;
    let center = (((r.top + r.bottom) / 2) as isize) << 16 | ((r.left + r.right) / 2) as isize;
    Some([(WM_LBUTTONDOWN, 1, center), (WM_LBUTTONUP, 0, center)])
}
unsafe fn exercise(mut app: Box<App>) -> (Box<App>, i32) {
    for (action, page, tab) in [
        (Action::Settings, 2, 0),
        (Action::Tab(1), 2, 1),
        (Action::Tab(0), 2, 0),
        (Action::Hotkey, 2, 0),
    ] {
        let Some(events) = click(&app, action) else {
            return (app, 24);
        };
        app = step(app, &events);
        if app.page != page || app.extra.tab != tab {
            return (app, 25);
        }
    }
    if !app.extra.record {
        return (app, 26);
    }
    app = step(app, &[(WM_KEYDOWN, VK_ESCAPE as usize, 0)]);
    if app.page != 2 || app.extra.record {
        return (app, 27);
    }
    app = step(app, &[(WM_KEYDOWN, VK_ESCAPE as usize, 0)]);
    if app.page != 0 {
        return (app, 28);
    }
    app = step(app, &[(WM_KEYDOWN, VK_TAB as usize, 0)]);
    if app.extra.focus != Some(Action::Collapse) {
        return (app, 29);
    }
    app = step(app, &[(WM_KEYDOWN, VK_ESCAPE as usize, 0)]);
    let Some(events) = click(&app, Action::Settings) else {
        return (app, 30);
    };
    app = step(app, &events);
    SendMessageW(app.h, WM_CLOSE, 0, 0);
    app = step(app, &[]);
    if app.page != 0 || IsWindow(app.h) == 0 {
        return (app, 31);
    }
    (app, 0)
}
pub unsafe fn run() -> i32 {
    let class = w(&format!("Strata.Test.{}", GetCurrentProcessId()));
    let module = GetModuleHandleW(null());
    let icon = ui::icon();
    if icon.is_null() {
        return 8;
    }
    let wc = WNDCLASSW {
        style: CS_DBLCLKS,
        lpfnWndProc: Some(proc),
        hInstance: module,
        hIcon: icon,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    if RegisterClassW(&wc) == 0 {
        return 9;
    }
    let d = GetDpiForSystem().max(96) as i32;
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class.as_ptr(),
        w("Strata self-test").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        0,
        0,
        1160 * d / 96,
        770 * d / 96,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if h.is_null() {
        return 10;
    }
    let mut app = Box::new(App::new(
        h,
        icon,
        json!({"updates":false,"guard":false,"theme":2}),
        PathBuf::new(),
    ));
    let mut result = check(&mut app);
    if result == 0 {
        app.page = 0;
        app.hits.clear();
        app = desktop::during(app, || {
            SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                920 * d / 96,
                680 * d / 96,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            SendMessageW(h, WM_PAINT, 0, 0);
        });
        if app.hits.is_empty() || !GetPropW(h, w("FW.Modal").as_ptr()).is_null() {
            result = 23
        }
    }
    if result == 0 {
        (app, result) = exercise(app);
    }
    app.cleanup();
    DestroyWindow(h);
    DestroyIcon(icon);
    UnregisterClassW(class.as_ptr(), module);
    result
}
