//! Ask the local OS whether the computer has a route off the machine.
//! No probes, DNS names or failure streaks. A missing site is a page error.

#[cfg(target_os = "macos")]
pub(super) fn disconnected() -> bool {
    use std::ffi::c_void;
    #[link(name = "SystemConfiguration", kind = "framework")]
    unsafe extern "C" {
        fn SCNetworkReachabilityCreateWithAddress(
            allocator: *const c_void,
            address: *const libc::sockaddr,
        ) -> *const c_void;
        fn SCNetworkReachabilityGetFlags(target: *const c_void, flags: *mut u32) -> u8;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(value: *const c_void);
    }
    const REACHABLE: u32 = 1 << 1;
    // The unspecified address asks about the default route. Both families
    // must be known to be down before declaring the whole machine offline.
    fn down(family: i32, len: usize) -> bool {
        // SAFETY: sockaddr_storage fits both socket addresses and lives across the call.
        // Create returns an owned object, released once after the synchronous query.
        unsafe {
            let mut addr: libc::sockaddr_storage = std::mem::zeroed();
            addr.ss_len = len as u8;
            addr.ss_family = family as u8;
            let target = SCNetworkReachabilityCreateWithAddress(
                std::ptr::null(),
                std::ptr::from_ref(&addr).cast(),
            );
            if target.is_null() {
                return false;
            }
            let mut flags = 0;
            let ok = SCNetworkReachabilityGetFlags(target, &mut flags);
            CFRelease(target);
            ok != 0 && flags & REACHABLE == 0
        }
    }
    down(libc::AF_INET, size_of::<libc::sockaddr_in>())
        && down(libc::AF_INET6, size_of::<libc::sockaddr_in6>())
}

#[cfg(target_os = "windows")]
pub(super) fn disconnected() -> bool {
    #[link(name = "wininet")]
    unsafe extern "system" {
        fn InternetGetConnectedState(flags: *mut u32, reserved: u32) -> i32;
    }
    let mut flags = 0;
    // SAFETY: output storage is valid for the call. The reserved argument must be zero.
    unsafe { InternetGetConnectedState(&mut flags, 0) == 0 }
}

#[cfg(target_os = "linux")]
pub(super) fn disconnected() -> bool {
    let Ok(v4) = std::fs::read_to_string("/proc/net/route") else { return false };
    let v6 = std::fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    !v4.lines().any(|l| l.split_whitespace().nth(1) == Some("00000000"))
        && !v6.lines().any(|l| {
            l.starts_with("00000000000000000000000000000000 00 ")
                && l.split_whitespace().last() != Some("lo")
        })
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(super) fn disconnected() -> bool {
    false
}
