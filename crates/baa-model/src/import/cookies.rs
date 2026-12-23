//! Another browser's cookies, so its signed-in sites are signed in here. Chromium encrypts
//! them with a key in the login Keychain: macOS asks the user before it gives baa that key.

use rusqlite::Connection;

use super::{with_copy, Error, Source, SourceKind, CHROMIUM_EPOCH};

/// No `Debug`: `value` signs in as the user, and must not reach a log.
#[derive(Clone, PartialEq, Eq)]
pub struct Cookie {
    /// ".example.com" covers subdomains, "example.com" is that host alone.
    pub host: String,
    pub name: String,
    pub value: String,
    pub path: String,
    /// Unix seconds; `None` ends with the browser session.
    pub expires: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<&'static str>,
    pub https: bool,
}

/// The cookies of each of one browser's `profiles`. Blocks while macOS asks the user, once,
/// for the Keychain key, so not for the main thread.
// ponytail: partitioned cookies (embeds) stay behind; they sign in to nothing on their own.
pub fn read_cookies(profiles: &[Source]) -> Result<Vec<Vec<Cookie>>, Error> {
    let mut key = None;
    profiles
        .iter()
        .map(|source| match source.kind {
            SourceKind::Chromium { keychain } => {
                let file = ["Cookies", "Network/Cookies"].map(|f| source.dir.join(f)).into_iter().find(|f| f.is_file());
                let Some(file) = file else { return Ok(Vec::new()) };
                let key = match key {
                    Some(key) => key,
                    None => *key.insert(crypto::key(&crypto::keychain_password(keychain)?)?),
                };
                with_copy(&file, |conn| chromium(conn, &key))
            }
            SourceKind::Firefox => with_copy(&source.dir.join("cookies.sqlite"), firefox),
        })
        .collect()
}

fn chromium(conn: &Connection, key: &[u8; 16]) -> Result<Vec<Cookie>, Error> {
    // From schema 24 the plaintext starts with the SHA-256 of the cookie's host.
    let version: String = conn.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get(0))?;
    let prefix = if version.parse::<u32>()? >= 24 { 32 } else { 0 };
    let mut stmt = conn.prepare(
        "SELECT host_key, name, value, encrypted_value, path, has_expires, expires_utc / 1000000 - ?1, \
         is_secure, is_httponly, samesite, source_scheme FROM cookies \
         WHERE top_frame_site_key = '' AND (has_expires = 0 OR expires_utc / 1000000 - ?1 > ?2)",
    )?;
    let mut rows = stmt.query([CHROMIUM_EPOCH, crate::now() as i64])?;
    let mut out = Vec::new();
    while let Some(r) = rows.next()? {
        let encrypted: Vec<u8> = r.get(3)?;
        let value = match encrypted.strip_prefix(b"v10") {
            Some(sealed) => crypto::decrypt(key, sealed).and_then(|p| String::from_utf8(p.get(prefix..)?.to_vec()).ok()),
            None => Some(r.get(2)?),
        };
        // One cookie this key does not open is not worth losing the rest for.
        let Some(value) = value else { continue };
        out.push(Cookie {
            host: r.get(0)?,
            name: r.get(1)?,
            value,
            path: r.get(4)?,
            expires: r.get::<_, bool>(5)?.then(|| r.get(6)).transpose()?,
            secure: r.get(7)?,
            http_only: r.get(8)?,
            same_site: match r.get(9)? {
                0 => Some("None"),
                1 => Some("Lax"),
                2 => Some("Strict"),
                _ => None,
            },
            https: r.get::<_, i64>(10)? == 2,
        });
    }
    Ok(out)
}

fn firefox(conn: &Connection) -> Result<Vec<Cookie>, Error> {
    let mut stmt = conn.prepare(
        "SELECT host, name, value, path, expiry, isSecure, isHttpOnly, sameSite, schemeMap FROM moz_cookies \
         WHERE originAttributes = ''",
    )?;
    let rows = stmt.query_map([], |r| {
        let expiry: i64 = r.get(4)?;
        let secure = r.get(5)?;
        Ok(Cookie {
            host: r.get(0)?,
            name: r.get(1)?,
            value: r.get(2)?,
            path: r.get(3)?,
            // Seconds, and milliseconds in newer versions.
            expires: Some(if expiry > 100_000_000_000 { expiry / 1000 } else { expiry }),
            secure,
            http_only: r.get(6)?,
            // 0 is both "None" and, in older versions, "not set"; only a secure cookie may be "None".
            same_site: match r.get(7)? {
                0 if secure => Some("None"),
                1 => Some("Lax"),
                2 => Some("Strict"),
                _ => None,
            },
            https: r.get::<_, i64>(8)? & 2 != 0,
        })
    })?;
    let now = crate::now() as i64;
    let all: Vec<Cookie> = rows.collect::<Result<_, _>>()?;
    Ok(all.into_iter().filter(|c| c.expires.is_none_or(|e| e > now)).collect())
}

/// Chromium's OSCrypt on macOS: AES-128-CBC under a key stretched from the Keychain password.
#[cfg(target_os = "macos")]
mod crypto {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use super::Error;

    // CommonCrypto (libSystem) and the Keychain: both are part of macOS, so no crate for them.
    extern "C" {
        fn CCKeyDerivationPBKDF(algorithm: u32, password: *const u8, password_len: usize, salt: *const u8, salt_len: usize, prf: u32, rounds: u32, key: *mut u8, key_len: usize) -> i32;
        fn CCCrypt(op: u32, algorithm: u32, options: u32, key: *const u8, key_len: usize, iv: *const u8, input: *const u8, input_len: usize, output: *mut u8, output_len: usize, moved: *mut usize) -> i32;
    }
    #[link(name = "Security", kind = "framework")]
    extern "C" {
        // Deprecated, and the only call for the login Keychain that needs no CoreFoundation dictionaries.
        fn SecKeychainFindGenericPassword(keychain: *const c_void, service_len: u32, service: *const u8, account_len: u32, account: *const u8, password_len: *mut u32, password: *mut *mut c_void, item: *mut *mut c_void) -> i32;
        fn SecKeychainItemFreeContent(attributes: *mut c_void, data: *mut c_void) -> i32;
    }
    const ERR_USER_CANCELED: i32 = -128;
    const ERR_AUTH_FAILED: i32 = -25293;
    const CC_PBKDF2: u32 = 2;
    const CC_PRF_HMAC_SHA1: u32 = 1;
    const CC_DECRYPT: u32 = 1;
    const CC_AES: u32 = 0;
    const CC_PKCS7: u32 = 1;
    const IV: [u8; 16] = [b' '; 16];

    pub fn keychain_password(service: &str) -> Result<Vec<u8>, Error> {
        let (mut len, mut data) = (0, null_mut());
        // SAFETY: `service` outlives the call; on success `data` holds `len` bytes, freed once below.
        unsafe {
            let status = SecKeychainFindGenericPassword(null(), service.len() as u32, service.as_ptr(), 0, null(), &mut len, &mut data, null_mut());
            match status {
                0 => {}
                ERR_USER_CANCELED | ERR_AUTH_FAILED => return Err("you did not allow it in your Keychain".into()),
                _ => return Err(format!("your Keychain gave no \u{201C}{service}\u{201D} ({status})").into()),
            }
            let password = std::slice::from_raw_parts(data.cast::<u8>(), len as usize).to_vec();
            SecKeychainItemFreeContent(null_mut(), data);
            Ok(password)
        }
    }

    pub fn key(password: &[u8]) -> Result<[u8; 16], Error> {
        let (salt, mut key) = (b"saltysalt", [0; 16]);
        // SAFETY: every pointer goes with its own buffer's length.
        let status = unsafe {
            CCKeyDerivationPBKDF(CC_PBKDF2, password.as_ptr(), password.len(), salt.as_ptr(), salt.len(), CC_PRF_HMAC_SHA1, 1003, key.as_mut_ptr(), key.len())
        };
        if status == 0 { Ok(key) } else { Err(format!("deriving the cookie key: {status}").into()) }
    }

    pub fn decrypt(key: &[u8; 16], sealed: &[u8]) -> Option<Vec<u8>> {
        crypt(CC_DECRYPT, key, sealed)
    }

    pub(super) fn crypt(op: u32, key: &[u8; 16], input: &[u8]) -> Option<Vec<u8>> {
        let (mut out, mut moved) = (vec![0; input.len() + 16], 0);
        // SAFETY: every pointer goes with its own buffer's length; CCCrypt writes at most `out.len()`.
        let status = unsafe {
            CCCrypt(op, CC_AES, CC_PKCS7, key.as_ptr(), key.len(), IV.as_ptr(), input.as_ptr(), input.len(), out.as_mut_ptr(), out.len(), &mut moved)
        };
        out.truncate(moved);
        (status == 0).then_some(out)
    }
}

// ponytail: Windows seals cookies with DPAPI and an app-bound key, which only that browser opens.
#[cfg(not(target_os = "macos"))]
mod crypto {
    use super::Error;

    pub fn keychain_password(_: &str) -> Result<Vec<u8>, Error> {
        Err("accounts can be imported on macOS only".into())
    }
    pub fn key(_: &[u8]) -> Result<[u8; 16], Error> {
        Ok([0; 16])
    }
    pub fn decrypt(_: &[u8; 16], _: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn chromium_cookies_open_with_the_keychain_key() {
        // `python3 -c "import hashlib; print(hashlib.pbkdf2_hmac('sha1', b'peanuts', b'saltysalt', 1003, 16).hex())"`
        let key = crypto::key(b"peanuts").unwrap();
        assert_eq!(key.map(|b| format!("{b:02x}")).concat(), "d9a09d499b4e1b7461f28e67972c6dbd");
        let seal = |text: &[u8]| [b"v10".as_slice(), &crypto::crypt(0, &key, text).unwrap()].concat();
        let hashed = |text: &str| seal(&[&[7; 32], text.as_bytes()].concat());

        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT, value TEXT); INSERT INTO meta VALUES ('version', '24');
             CREATE TABLE cookies (host_key TEXT, top_frame_site_key TEXT, name TEXT, value TEXT, encrypted_value BLOB, path TEXT,
               has_expires INTEGER, expires_utc INTEGER, is_secure INTEGER, is_httponly INTEGER, samesite INTEGER, source_scheme INTEGER);",
        )
        .unwrap();
        let far = (crate::now() as i64 + 1000 + CHROMIUM_EPOCH) * 1_000_000;
        let add = |host: &str, partition: &str, name: &str, value: &str, sealed: Vec<u8>, expires: Option<i64>, same_site: i64| {
            conn.execute(
                "INSERT INTO cookies VALUES (?1, ?2, ?3, ?4, ?5, '/', ?6, ?7, 1, 1, ?8, 2)",
                rusqlite::params![host, partition, name, value, sealed, expires.is_some(), expires.unwrap_or(0), same_site],
            )
            .unwrap();
        };
        add(".a.com", "", "sid", "", hashed("secret"), Some(far), 0);
        add("b.com", "", "session", "", hashed(""), None, -1);
        add("c.com", "", "plain", "text", Vec::new(), None, 1);
        add("d.com", "", "expired", "", hashed("x"), Some(5), 0);
        add("e.com", "https://top.com", "embed", "", hashed("x"), None, 0);
        add("f.com", "", "other-key", "", b"v10not sixteen bytes".to_vec(), None, 0);
        let got = chromium(&conn, &key).unwrap();
        let got: Vec<_> = got.iter().map(|c| (c.host.as_str(), c.value.as_str(), c.expires.is_some(), c.same_site, c.secure && c.http_only && c.https)).collect();
        assert_eq!(got, [(".a.com", "secret", true, Some("None"), true), ("b.com", "", false, None, true), ("c.com", "text", false, Some("Lax"), true)]);
    }

    #[test]
    fn firefox_cookies_take_seconds_or_milliseconds() {
        let conn = Connection::open_in_memory().unwrap();
        let far = crate::now() as i64 + 1000;
        conn.execute_batch(&format!(
            "CREATE TABLE moz_cookies (host TEXT, name TEXT, value TEXT, path TEXT, expiry INTEGER, isSecure INTEGER,
               isHttpOnly INTEGER, sameSite INTEGER, schemeMap INTEGER, originAttributes TEXT);
             INSERT INTO moz_cookies VALUES ('.a.com', 's', '1', '/', {far}, 1, 1, 0, 2, ''), ('b.com', 'ms', '2', '/', {far}999, 0, 0, 0, 1, ''),
               ('c.com', 'old', '3', '/', 5, 0, 0, 0, 1, ''), ('d.com', 'container', '4', '/', {far}, 0, 0, 0, 1, '^userContextId=2');"
        ))
        .unwrap();
        let got = firefox(&conn).unwrap();
        let got: Vec<_> = got.iter().map(|c| (c.host.as_str(), c.expires, c.same_site, c.https)).collect();
        assert_eq!(got, [(".a.com", Some(far), Some("None"), true), ("b.com", Some(far), None, false)]);
    }
}
