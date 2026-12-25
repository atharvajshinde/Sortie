//! Free space of a disk. The standard library cannot tell, so this asks the
//! system. The two calls below are the only `unsafe` code of the crate.

#![allow(unsafe_code)] // One system call per platform, see above.

use std::io;
use std::path::Path;

/// Bytes that this user may still write to the disk that holds `dir`, which
/// must exist.
#[cfg(unix)]
pub fn free_bytes(dir: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;

    let path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `path` ends in a zero and `stat` has room for the answer; both
    // live until the call returns.
    let failed = unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0;
    if failed {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call succeeded and filled it in, and all of its fields may
    // be zero anyway.
    let stat = unsafe { stat.assume_init() };
    // The width of these differs between systems.
    #[allow(clippy::unnecessary_cast)]
    let (blocks, size) = (stat.f_bavail as u64, stat.f_frsize as u64);
    Ok(blocks.saturating_mul(size))
}

/// Bytes that this user may still write to the disk that holds `dir`, which
/// must exist.
#[cfg(windows)]
pub fn free_bytes(dir: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory: *const u16,
            free_to_caller: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }

    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: `path` ends in a zero and `free` is a valid place for the
    // answer; the call accepts null for the two that are not wanted.
    let done = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &raw mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if done == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_has_a_size_and_nowhere_has_none() {
        assert!(free_bytes(&std::env::temp_dir()).expect("asks") > 0);
        assert!(free_bytes(Path::new("/no/such/folder")).is_err());
    }
}
