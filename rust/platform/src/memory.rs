//! Giving idle memory back (Native/Memory.cs).

use windows::Win32::System::Memory::{HeapSetInformation, HEAP_INFORMATION_CLASS};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;

#[repr(C)]
struct HeapOptimizeResourcesInformation {
    version: u32,
    flags: u32,
}

/// Has the heaps give up what they keep cached and hands idle pages back to Windows. Called only
/// when the app goes quiet (after startup, when you switch to another app, after closing the notes
/// list), so the cost of paging back in is paid rarely and only by the note you touch next.
pub fn trim() {
    const HEAP_OPTIMIZE_RESOURCES: HEAP_INFORMATION_CLASS = HEAP_INFORMATION_CLASS(3);
    let info = HeapOptimizeResourcesInformation { version: 1, flags: 0 };
    unsafe {
        let _ = HeapSetInformation(None, HEAP_OPTIMIZE_RESOURCES, Some(&info as *const _ as _), size_of_val(&info));
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn trims_without_breaking_the_heap() {
        let before = vec![7u8; 1 << 20];
        super::trim();
        assert!(before.iter().all(|&b| b == 7));
    }
}
