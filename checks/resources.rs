//! Read only process resource counters. No input, window or application data.
use std::{
    ffi::c_void,
    fs::File,
    io::Write,
    time::{Duration, Instant},
};
#[link(name = "user32")]
extern "system" {
    fn GetGuiResources(process: *mut c_void, flags: u32) -> u32;
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn GetProcessTimes(
        p: *mut c_void,
        create: *mut u64,
        exit: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    fn GetProcessHandleCount(p: *mut c_void, count: *mut u32) -> i32;
    fn CloseHandle(p: *mut c_void) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut u32) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut u32) -> i32;
    fn K32GetProcessMemoryInfo(p: *mut c_void, counts: *mut usize, size: u32) -> i32;
}
unsafe fn thread_count(id: u32) -> u32 {
    let snapshot = CreateToolhelp32Snapshot(4, 0);
    if snapshot as isize == -1 {
        return 0;
    }
    let mut entry = [0u32; 7];
    entry[0] = std::mem::size_of_val(&entry) as _;
    let mut ok = Thread32First(snapshot, entry.as_mut_ptr());
    let mut n = 0;
    while ok != 0 {
        if entry[0] >= 16 && entry[3] == id {
            n += 1;
        }
        entry[0] = std::mem::size_of_val(&entry) as _;
        ok = Thread32Next(snapshot, entry.as_mut_ptr());
    }
    CloseHandle(snapshot);
    n
}
fn main() {
    let a: Vec<_> = std::env::args().collect();
    let seconds = a[3].parse::<u64>().unwrap();
    let start = Instant::now();
    let mut out = File::create(&a[2]).unwrap();
    let mut base = None;
    writeln!(
        out,
        "seconds,cpu_seconds,private_bytes,working_set,handles,gdi,user_objects,cores,threads"
    )
    .unwrap();
    unsafe {
        let id = a[1].parse().unwrap();
        let p = OpenProcess(0x1000 | 0x400, 0, id);
        assert!(!p.is_null());
        loop {
            let mut mem = [0usize; 10];
            let (mut c, mut e, mut k, mut u, mut handles) = (0, 0, 0, 0, 0);
            if GetProcessTimes(p, &mut c, &mut e, &mut k, &mut u) == 0 || e != 0 {
                break;
            }
            if K32GetProcessMemoryInfo(p, mem.as_mut_ptr(), 80) == 0 {
                break;
            }
            GetProcessHandleCount(p, &mut handles);
            let elapsed = start.elapsed();
            let cost = (u + k - *base.get_or_insert(u + k)) as f64 / 1e7;
            writeln!(
                out,
                "{:.3},{:.6},{},{},{},{},{},{},{}",
                elapsed.as_secs_f64(),
                cost,
                mem[9],
                mem[2],
                handles,
                GetGuiResources(p, 0),
                GetGuiResources(p, 1),
                std::thread::available_parallelism().unwrap(),
                thread_count(id)
            )
            .unwrap();
            out.flush().unwrap();
            if elapsed.as_secs() >= seconds {
                break;
            }
            std::thread::sleep(Duration::from_secs(5));
        }
        CloseHandle(p);
    }
}
