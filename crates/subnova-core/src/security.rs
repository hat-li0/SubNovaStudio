use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use subtle::ConstantTimeEq;
use thiserror::Error;
use url::Url;

#[derive(Debug, Error)]
pub enum SecurityError {
    #[error("Invalid endpoint URL: {0}")]
    InvalidUrl(String),
    #[error("Blocked endpoint host or IP: {0}")]
    BlockedEndpoint(String),
    #[error("Vault I/O error: {0}")]
    VaultIo(#[from] std::io::Error),
    #[error("Vault serialization error: {0}")]
    VaultSerde(#[from] serde_json::Error),
    #[error("Vault encryption/decryption error: {0}")]
    VaultCrypto(String),
}

pub fn generate_session_token() -> String {
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn verify_session_token(expected: &str, provided: &str) -> bool {
    let a = expected.as_bytes();
    let b = provided.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

pub fn validate_endpoint_url(raw: &str) -> Result<Url, SecurityError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SecurityError::InvalidUrl("Empty URL".to_string()));
    }
    let parsed = Url::parse(trimmed).map_err(|e| SecurityError::InvalidUrl(e.to_string()))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(SecurityError::BlockedEndpoint(format!(
                "Disallowed scheme: {other}"
            )));
        }
    }

    let host = parsed
        .host_str()
        .ok_or_else(|| SecurityError::InvalidUrl("Missing host".to_string()))?;
    let host_lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host_lower.is_empty() {
        return Err(SecurityError::InvalidUrl("Empty host".to_string()));
    }

    const BLOCKED_HOSTS: [&str; 4] = [
        "169.254.169.254",
        "metadata.google.internal",
        "metadata.goog",
        "100.100.100.200",
    ];
    if BLOCKED_HOSTS.contains(&host_lower.as_str()) {
        return Err(SecurityError::BlockedEndpoint(format!(
            "Cloud metadata host blocked: {host_lower}"
        )));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if ip.is_multicast() || ip.is_unspecified() {
            return Err(SecurityError::BlockedEndpoint(format!(
                "Multicast or unspecified IP blocked: {ip}"
            )));
        }
        match ip {
            IpAddr::V4(v4) => {
                if v4.is_link_local() {
                    return Err(SecurityError::BlockedEndpoint(format!(
                        "Link-local IPv4 blocked: {v4}"
                    )));
                }
            }
            IpAddr::V6(v6) => {
                if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                    if mapped_v4.is_link_local()
                        || mapped_v4.is_multicast()
                        || mapped_v4.is_unspecified()
                        || mapped_v4.to_string() == "169.254.169.254"
                        || mapped_v4.to_string() == "100.100.100.200"
                    {
                        return Err(SecurityError::BlockedEndpoint(format!(
                            "Blocked IPv4-mapped IPv6 address: {v6}"
                        )));
                    }
                }
                let seg0 = v6.segments()[0];
                if (seg0 & 0xffc0) == 0xfe80 {
                    return Err(SecurityError::BlockedEndpoint(format!(
                        "Link-local IPv6 blocked: {v6}"
                    )));
                }
            }
        }
    }

    Ok(parsed)
}

pub fn is_disallowed_external_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            let is_cgnat = octets[0] == 100 && (octets[1] & 0b1100_0000) == 64;
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || is_cgnat
                || v4.is_multicast()
                || v4.is_unspecified()
                || v4.is_broadcast()
        }
        IpAddr::V6(v6) => {
            if let Some(mapped_v4) = v6.to_ipv4_mapped() {
                return is_disallowed_external_ip(IpAddr::V4(mapped_v4));
            }
            if let Some(compat_v4) = v6.to_ipv4() {
                if !v6.is_loopback() && !v6.is_unspecified() {
                    return is_disallowed_external_ip(IpAddr::V4(compat_v4));
                }
            }
            let seg0 = v6.segments()[0];
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unspecified()
                || is_link_local
                || is_unique_local
        }
    }
}

pub async fn validate_external_research_url(raw: &str) -> Result<Url, SecurityError> {
    let parsed = validate_endpoint_url(raw)?;
    let host = parsed
        .host_str()
        .ok_or_else(|| SecurityError::InvalidUrl("Missing host".to_string()))?;
    let host_lower = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if host_lower == "localhost" || host_lower.ends_with(".localhost") {
        return Err(SecurityError::BlockedEndpoint(format!(
            "Localhost blocked for external research: {host_lower}"
        )));
    }

    if let Ok(ip) = host_lower.parse::<IpAddr>() {
        if is_disallowed_external_ip(ip) {
            return Err(SecurityError::BlockedEndpoint(format!(
                "Disallowed external IP: {ip}"
            )));
        }
        return Ok(parsed);
    }

    let port = parsed.port_or_known_default().unwrap_or(443);
    let resolved: Vec<std::net::SocketAddr> =
        tokio::net::lookup_host((host_lower.as_str(), port))
            .await
            .map_err(|e| {
                SecurityError::BlockedEndpoint(format!(
                    "DNS lookup failed for {host_lower}: {e}"
                ))
            })?
            .collect();

    if resolved.is_empty() {
        return Err(SecurityError::BlockedEndpoint(format!(
            "No addresses resolved for {host_lower}"
        )));
    }

    for addr in resolved {
        if is_disallowed_external_ip(addr.ip()) {
            return Err(SecurityError::BlockedEndpoint(format!(
                "Resolved private or local IP {} for {host_lower}",
                addr.ip()
            )));
        }
    }

    Ok(parsed)
}

pub fn is_allowed_ws_origin(origin: Option<&str>) -> bool {
    let Some(raw) = origin else {
        return true;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("null") {
        return false;
    }
    let Ok(parsed) = Url::parse(trimmed) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let host_norm = host.trim_matches(['[', ']']).to_ascii_lowercase();
    if parsed.scheme() == "tauri" && host_norm == "localhost" {
        return true;
    }
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    matches!(
        host_norm.as_str(),
        "localhost" | "127.0.0.1" | "::1" | "tauri.localhost"
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MaskedKeyStatus {
    pub configured: bool,
    pub masked: String,
}

#[derive(Debug, Clone)]
pub struct SecretVault {
    path: PathBuf,
    inner: Arc<Mutex<Option<HashMap<String, String>>>>,
}

impl SecretVault {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            inner: Arc::new(Mutex::new(None)),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read_from_disk(&self) -> Result<HashMap<String, String>, SecurityError> {
        if !self.path.exists() {
            return Ok(HashMap::new());
        }
        let b64 = fs::read_to_string(&self.path)?;
        let trimmed = b64.trim();
        if trimmed.is_empty() {
            return Ok(HashMap::new());
        }
        let raw_bytes = STANDARD
            .decode(trimmed)
            .map_err(|e| SecurityError::VaultCrypto(e.to_string()))?;
        let plain_bytes = unprotect_bytes(&raw_bytes)?;
        let map: HashMap<String, String> = serde_json::from_slice(&plain_bytes)?;
        Ok(map)
    }

    fn write_to_disk(&self, map: &HashMap<String, String>) -> Result<(), SecurityError> {
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let plain = serde_json::to_vec(map)?;
        let protected = protect_bytes(&plain)?;
        let encoded = STANDARD.encode(protected);

        let tmp_path = parent.join(format!(".vault.tmp.{}", generate_session_token()));
        let write_res = (|| -> Result<(), SecurityError> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(encoded.as_bytes())?;
            file.sync_all()?;
            drop(file);
            Ok(())
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }

        if let Err(err) = crate::fs_atomic::atomic_replace_file(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(SecurityError::VaultIo(err));
        }
        Ok(())
    }

    pub fn load_all(&self) -> Result<HashMap<String, String>, SecurityError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ref cached) = *guard {
            return Ok(cached.clone());
        }
        let loaded = self.read_from_disk()?;
        *guard = Some(loaded.clone());
        Ok(loaded)
    }

    pub fn save_all(&self, map: &HashMap<String, String>) -> Result<(), SecurityError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.write_to_disk(map)?;
        *guard = Some(map.clone());
        Ok(())
    }

    pub fn get(&self, provider: &str) -> Result<Option<String>, SecurityError> {
        let key_name = provider.trim().to_ascii_lowercase();
        let map = self.load_all()?;
        Ok(map.get(&key_name).cloned().filter(|v| !v.is_empty()))
    }

    pub fn set(&self, provider: &str, api_key: &str) -> Result<(), SecurityError> {
        let key_name = provider.trim().to_ascii_lowercase();
        let trimmed_val = api_key.trim();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = match *guard {
            Some(ref cached) => cached.clone(),
            None => self.read_from_disk()?,
        };
        if trimmed_val.is_empty() {
            map.remove(&key_name);
        } else {
            map.insert(key_name, trimmed_val.to_string());
        }
        self.write_to_disk(&map)?;
        *guard = Some(map);
        Ok(())
    }

    pub fn delete(&self, provider: &str) -> Result<(), SecurityError> {
        let key_name = provider.trim().to_ascii_lowercase();
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = match *guard {
            Some(ref cached) => cached.clone(),
            None => self.read_from_disk()?,
        };
        map.remove(&key_name);
        self.write_to_disk(&map)?;
        *guard = Some(map);
        Ok(())
    }

    pub fn get_masked_status(&self) -> Result<HashMap<String, MaskedKeyStatus>, SecurityError> {
        let map = self.load_all()?;
        let mut out = HashMap::new();
        for (provider, secret) in map {
            if secret.is_empty() {
                continue;
            }
            out.insert(
                provider,
                MaskedKeyStatus {
                    configured: true,
                    masked: mask_secret(&secret),
                },
            );
        }
        Ok(out)
    }
}

pub fn mask_secret(secret: &str) -> String {
    let chars: Vec<char> = secret.chars().collect();
    if chars.len() >= 10 {
        let first4: String = chars.iter().take(4).collect();
        let last4: String = chars.iter().skip(chars.len() - 4).collect();
        format!("{first4}••••{last4}")
    } else {
        "••••••••".to_string()
    }
}

#[cfg(target_os = "windows")]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, SecurityError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    let desc: Vec<u16> = "SubNovaStudioVault\0".encode_utf16().collect();

    // SAFETY: input points to valid slice `plain`; output is freed with LocalFree.
    let ok = unsafe {
        CryptProtectData(
            &input,
            desc.as_ptr(),
            null(),
            null_mut(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(SecurityError::VaultCrypto(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    // SAFETY: output.pbData is valid for output.cbData bytes and allocated by DPAPI.
    let result = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let vec = slice.to_vec();
        LocalFree(output.pbData as _);
        vec
    };
    Ok(result)
}

#[cfg(target_os = "windows")]
fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, SecurityError> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: input points to valid slice `cipher`; output is freed with LocalFree.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null_mut(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(SecurityError::VaultCrypto(
            std::io::Error::last_os_error().to_string(),
        ));
    }
    // SAFETY: output.pbData is valid for output.cbData bytes and allocated by DPAPI.
    let result = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let vec = slice.to_vec();
        LocalFree(output.pbData as _);
        vec
    };
    Ok(result)
}

#[cfg(not(target_os = "windows"))]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, SecurityError> {
    Ok(plain.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, SecurityError> {
    Ok(cipher.to_vec())
}

/// Builds a Win32 `OPENFILENAMEW` `lpstrFilter` buffer preserving embedded NULs (`\0`)
/// and terminating with a double NUL (`\0\0`).
pub fn build_win32_filter(pairs: &[(&str, &str)]) -> Vec<u16> {
    let mut buf = Vec::new();
    for (label, pattern) in pairs {
        buf.extend(label.encode_utf16());
        buf.push(0);
        buf.extend(pattern.encode_utf16());
        buf.push(0);
    }
    buf.push(0);
    buf
}

pub fn sanitize_upload_filename(raw: &str) -> String {
    let base = raw
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("upload.bin")
        .trim()
        .to_string();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('.').trim();
    if trimmed.is_empty() {
        "upload.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn temp_vault_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "subnova_vault_test_{}_{}_{}",
            label,
            std::process::id(),
            generate_session_token()
        ));
        fs::create_dir_all(&dir).expect("create temp vault dir");
        dir
    }

    #[test]
    fn concurrent_set_preserves_all_keys_without_corruption() {
        let dir = temp_vault_dir("concurrent");
        let path = dir.join("secrets.vault");
        let vault = SecretVault::new(path.clone());

        let count = 12usize;
        let mut handles = Vec::with_capacity(count);
        for i in 0..count {
            let v = vault.clone();
            handles.push(thread::spawn(move || {
                v.set(&format!("provider_{i}"), &format!("secret-value-{i}"))
            }));
        }

        for h in handles {
            h.join().expect("thread join").expect("vault set succeeds");
        }

        let all = vault.load_all().expect("load_all from cache");
        assert_eq!(all.len(), count);

        // Fresh handle forces read from disk to verify atomic persistence.
        let reloaded = SecretVault::new(path).load_all().expect("reload from disk");
        assert_eq!(reloaded.len(), count);
        for i in 0..count {
            assert_eq!(
                reloaded.get(&format!("provider_{i}")).map(String::as_str),
                Some(format!("secret-value-{i}").as_str())
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_get_works_without_rereading_disk() {
        let dir = temp_vault_dir("cached");
        let path = dir.join("secrets.vault");
        let vault = SecretVault::new(path.clone());

        vault.set("openai", "sk-test-cached-12345").expect("set key");
        assert!(path.exists());
        fs::remove_file(&path).expect("remove vault file from disk");
        assert!(!path.exists());

        // Must still succeed using the in-memory cache without touching disk.
        let val = vault.get("openai").expect("cached get succeeds");
        assert_eq!(val.as_deref(), Some("sk-test-cached-12345"));

        let _ = fs::remove_dir_all(&dir);
    }
}
