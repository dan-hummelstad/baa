//! What the views do differently on macOS and Windows, beyond the keymap.

pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// Wording that names a key, a font or a system app.
pub(crate) const fn per_os(mac: &'static str, windows: &'static str) -> &'static str {
    if MAC { mac } else { windows }
}

#[cfg(unix)]
pub(crate) fn random(buf: &mut [u8]) -> std::io::Result<()> {
    std::io::Read::read_exact(&mut std::fs::File::open("/dev/urandom")?, buf)
}

#[cfg(windows)]
pub(crate) fn random(buf: &mut [u8]) -> std::io::Result<()> {
    use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    // SAFETY: writes the slice it is given; no algorithm handle goes with that flag.
    unsafe { BCryptGenRandom(None, buf, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().map_err(Into::into)
}

/// Unix seconds as the clock on the wall.
pub(crate) fn local_time(at: i64) -> Option<libc::tm> {
    let at = at as libc::time_t;
    // SAFETY: `localtime_r` (on Windows `localtime_s`) only writes the `tm` it is given, which is
    // zeroed and ours.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        let ok = !libc::localtime_r(&at, &mut tm).is_null();
        #[cfg(windows)]
        let ok = libc::localtime_s(&mut tm, &at) == 0;
        ok.then_some(tm)
    }
}

#[cfg(test)]
#[test]
fn random_bytes_differ() {
    let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
    random(&mut a).unwrap();
    random(&mut b).unwrap();
    assert!(a != b && a != [0; 32]);
}
