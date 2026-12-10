pub const CLOUD_SYNC_SCHEMA_SQL: &str = include_str!("../migrations/0001_cloud_sync.sql");

use folio_core::{sha256_hex, GroupRole};

/// 从 HTTP `Authorization: Bearer <token>` 请求头提取原始 Bearer Token
pub fn extract_bearer_token(auth_header: Option<&str>) -> Option<String> {
    let raw = auth_header?.trim();
    let rest = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?;
    let tok = rest.trim();
    if tok.is_empty() {
        None
    } else {
        Some(tok.to_string())
    }
}

/// 根据熵种子生成持久化 `Device Bearer Token`（明文返回客户端，服务端仅落盘 SHA-256 哈希）
pub fn mint_device_token(entropy_seed: &str) -> (String, String) {
    let digest = sha256_hex(entropy_seed.as_bytes());
    let plain = format!("fol_live_{}", &digest[..44]);
    let hash = sha256_hex(plain.as_bytes());
    (plain, hash)
}

/// 生成易读的课题组角色邀请码（如 `FOLIO-7K9M2P-STU` 或 `FOLIO-4B8Q1W-FAC`）
pub fn mint_invite_code(entropy_seed: &str, role: GroupRole) -> String {
    const ALPHABET: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    let digest = sha256_hex(entropy_seed.as_bytes());
    let bytes = digest.as_bytes();
    let mut middle = String::with_capacity(6);
    for i in 0..6 {
        let idx = (bytes[i * 3] as usize + bytes[i * 3 + 1] as usize) % ALPHABET.len();
        middle.push(ALPHABET[idx] as char);
    }
    let suffix = match role {
        GroupRole::Student => "STU",
        GroupRole::Faculty | GroupRole::Owner => "FAC",
    };
    format!("FOLIO-{middle}-{suffix}")
}

#[cfg(target_arch = "wasm32")]
mod wasm_worker;

#[cfg(not(target_arch = "wasm32"))]
pub mod native_relay;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_and_token_minting_work() {
        assert_eq!(
            extract_bearer_token(Some("Bearer fol_live_abc")),
            Some("fol_live_abc".to_string())
        );
        assert_eq!(extract_bearer_token(Some("Basic xyz")), None);

        let (plain, hash) = mint_device_token("seed-123");
        assert!(plain.starts_with("fol_live_"));
        assert_eq!(sha256_hex(plain.as_bytes()), hash);

        let stu_code = mint_invite_code("seed-stu", GroupRole::Student);
        let fac_code = mint_invite_code("seed-fac", GroupRole::Faculty);
        assert!(stu_code.starts_with("FOLIO-") && stu_code.ends_with("-STU"));
        assert!(fac_code.starts_with("FOLIO-") && fac_code.ends_with("-FAC"));
    }
}
