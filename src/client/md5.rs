//! PostgreSQL MD5 password authentication.

use crate::crypto::md5;

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// `"md5" + md5(md5(password + user) + salt)`, in lowercase hex.
pub(crate) fn password_hash(user: &str, password: &str, salt: [u8; 4]) -> String {
    let inner = hex(&md5(&[password.as_bytes(), user.as_bytes()].concat()));
    let outer = hex(&md5(&[inner.as_bytes(), &salt].concat()));
    format!("md5{outer}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_postgresql_md5_scheme() {
        // Computed independently with coreutils:
        // printf "$(printf secretapp | md5sum | cut -c1-32)\x01\x02\x03\x04" | md5sum
        assert_eq!(
            password_hash("app", "secret", [1, 2, 3, 4]),
            "md5911f527656472583a006e7727877b33e"
        );
    }
}
