//! What the views do differently on macOS and Windows, beyond the keymap.

pub(crate) const MAC: bool = cfg!(target_os = "macos");

/// Wording that names a key, a font or a system app.
pub(crate) const fn per_os(mac: &'static str, windows: &'static str) -> &'static str {
    if MAC { mac } else { windows }
}

/// Fills `buf` from the system's CSPRNG.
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

#[cfg(test)]
#[test]
fn random_bytes_differ() {
    let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
    random(&mut a).unwrap();
    random(&mut b).unwrap();
    assert!(a != b && a != [0; 32]);
}
