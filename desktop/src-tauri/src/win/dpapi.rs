//! Encryption at rest with Windows DPAPI (current-user scope, no entropy, no description, flags 0),
//! byte-compatible with the Python app's `winutil.protect/unprotect`, so the device token and the
//! logbook it wrote can still be read. Off Windows both are the identity (as in Python).

pub fn protect(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData};
        use windows::core::PCWSTR;
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut out)
            .map_err(|e| anyhow::anyhow!("CryptProtectData failed: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
        return Ok(bytes);
    }
    #[allow(unreachable_code)]
    Ok(data.to_vec())
}

pub fn unprotect(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::{HLOCAL, LocalFree};
        use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptUnprotectData};
        let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&input, None, None, None, None, 0, &mut out)
            .map_err(|e| anyhow::anyhow!("CryptUnprotectData failed: {e}"))?;
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
        return Ok(bytes);
    }
    #[allow(unreachable_code)]
    Ok(data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let plain = "阿洛 secret ✓".as_bytes();
        let sealed = protect(plain).unwrap();
        if cfg!(windows) {
            assert_ne!(sealed, plain);
        }
        assert_eq!(unprotect(&sealed).unwrap(), plain);
        if cfg!(windows) {
            assert!(unprotect(b"not a dpapi blob").is_err());
        }
    }

    /// The real token the Python app saved (if this PC has one) still opens. Never prints it.
    #[test]
    fn python_token_file_opens() {
        let Some(appdata) = std::env::var_os("APPDATA") else { return };
        let path = std::path::Path::new(&appdata).join("Alo").join("device.key");
        let Ok(blob) = std::fs::read(&path) else { return };
        let token = unprotect(&blob).expect("python token decrypts");
        let token = String::from_utf8(token).expect("utf-8 token");
        assert!(token.len() >= 20);
    }
}
