//! Standalone Windows process sampler. Query types only, never object names.
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null_mut, read_unaligned};

type Handle = *mut c_void;
const GROW: [u32; 3] = [0xc0000004, 0xc0000023, 0x80000005];

#[repr(C)]
#[derive(Clone, Copy)]
struct Entry {
    object: usize,
    pid: usize,
    value: usize,
    access: u32,
    stack: u16,
    kind: u16,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
struct TypeName {
    bytes: u16,
    capacity: u16,
    data: *const u16,
}

#[repr(C)]
struct ObjectType {
    name: TypeName,
    counters_attributes_and_access: [u32; 18],
    security_required: u8,
    maintain_handle_count: u8,
    index: u8,
    reserved: u8,
    pool_charges: [u32; 3],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQuerySystemInformation(class: u32, buffer: *mut c_void, len: u32, used: *mut u32) -> u32;
    fn NtQueryObject(handle: Handle, class: u32, buffer: *mut c_void, len: u32, used: *mut u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn GetProcessHandleCount(process: Handle, count: *mut u32) -> i32;
    fn K32GetProcessMemoryInfo(process: Handle, info: *mut c_void, len: u32) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Thread32First(snapshot: Handle, entry: *mut u32) -> i32;
    fn Thread32Next(snapshot: Handle, entry: *mut u32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetGuiResources(process: Handle, flags: u32) -> u32;
}

struct Owned(Handle);
impl Drop for Owned {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}

fn query(start: usize, mut call: impl FnMut(*mut c_void, u32, *mut u32) -> u32) -> Option<Vec<usize>> {
    let mut bytes = start;
    loop {
        let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let mut needed = 0;
        let status = call(buffer.as_mut_ptr().cast(), bytes as u32, &mut needed);
        if status == 0 { return Some(buffer) }
        if !GROW.contains(&status) || bytes >= 128 * 1024 * 1024 { return None }
        bytes = (bytes * 2).max(needed as usize);
    }
}

fn type_names() -> BTreeMap<u16, String> {
    // ObjectTypesInformation supplies the same type indices as the system snapshot,
    // including types (such as I/O rings) Windows won't let another process duplicate.
    let buffer = query(8192, |ptr, len, used| unsafe { NtQueryObject(null_mut(), 3, ptr, len, used) })
        .expect("ObjectTypesInformation failed");
    let bytes = buffer.len() * size_of::<usize>();
    let mut offset = size_of::<usize>();
    let mut names = BTreeMap::new();
    for _ in 0..(buffer[0] as u32) {
        assert!(offset + size_of::<ObjectType>() <= bytes);
        let kind = unsafe { &*buffer.as_ptr().cast::<u8>().add(offset).cast::<ObjectType>() };
        offset = (offset + size_of::<ObjectType>() + kind.name.capacity as usize).next_multiple_of(size_of::<usize>());
        assert!(offset <= bytes);
        let name = unsafe { std::slice::from_raw_parts(kind.name.data, kind.name.bytes as usize / 2) };
        assert!(names.insert(u16::from(kind.index), String::from_utf16_lossy(name)).is_none());
    }
    assert!(names.values().any(|name| name == "File"));
    names
}

pub fn sample(pid: u32) -> String {
    let opened = (pid != std::process::id()).then(|| Owned(unsafe { OpenProcess(0x400, 0, pid) }));
    let process = opened.as_ref().map_or_else(|| unsafe { GetCurrentProcess() }, |p| p.0);
    assert!(!process.is_null(), "OpenProcess({pid}): {}", std::io::Error::last_os_error());
    let snapshot = Owned(unsafe { CreateToolhelp32Snapshot(4, 0) });
    assert_ne!(snapshot.0 as isize, -1, "thread snapshot failed");
    let mut thread = [28, 0, 0, 0, 0, 0, 0]; // THREADENTRY32, including owner PID at index 3
    let mut exists = unsafe { Thread32First(snapshot.0, thread.as_mut_ptr()) };
    let mut threads = 0;
    while exists != 0 {
        threads += u32::from(thread[3] == pid);
        exists = unsafe { Thread32Next(snapshot.0, thread.as_mut_ptr()) };
    }
    drop(snapshot);

    let mut handles = 0;
    assert_ne!(unsafe { GetProcessHandleCount(process, &mut handles) }, 0);
    let gdi = unsafe { GetGuiResources(process, 0) };
    let user = unsafe { GetGuiResources(process, 1) };
    // PROCESS_MEMORY_COUNTERS_EX has two DWORDs followed by nine SIZE_Ts.
    let mut memory = [0usize; 8 / size_of::<usize>() + 9];
    let size = size_of::<[usize; 8 / size_of::<usize>() + 9]>() as u32;
    memory[0] = size as usize;
    assert_ne!(unsafe { K32GetProcessMemoryInfo(process, memory.as_mut_ptr().cast(), size) }, 0);
    let private = memory[memory.len() - 1];

    let buffer = query(1024 * 1024, |ptr, len, used| unsafe { NtQuerySystemInformation(64, ptr, len, used) })
        .expect("SystemExtendedHandleInformation failed");
    let capacity = (buffer.len() - 2) * size_of::<usize>() / size_of::<Entry>();
    assert!(buffer[0] <= capacity);
    let first = unsafe { buffer.as_ptr().add(2).cast::<Entry>() };
    let mut kinds = BTreeMap::new();
    for i in 0..buffer[0] {
        let entry = unsafe { read_unaligned(first.add(i)) };
        if entry.pid == pid as usize {
            *kinds.entry(entry.kind).or_insert(0) += 1;
        }
    }
    let mut names = type_names();
    let by_type: BTreeMap<_, _> = kinds.into_iter()
        .map(|(index, count)| (names.remove(&index).unwrap_or_else(|| format!("type#{index}")), count)).collect();
    let total: u32 = by_type.values().sum();
    assert!(total > 0, "no system handles for live PID {pid}");
    format!("handles={handles} gdi={gdi} user={user} threads={threads} private={private} typed={total} {by_type:?}")
}

#[allow(dead_code)]
fn main() {
    let pid = std::env::args().nth(1).expect("usage: handles-probe PID").parse().expect("numeric PID");
    println!("{}", sample(pid));
}
