//! Random values, and the hashes that they are stored as.

use anyhow::{Result, anyhow};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    let filled = SystemRandom::new().fill(&mut bytes);
    filled.map_err(|_| anyhow!("the system gives no random numbers"))?;
    Ok(bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The id of a record that is made `now`. Ids sort by that time.
pub fn id(now: DateTime<Utc>) -> Result<String> {
    let time = now.timestamp_millis();
    Ok(format!("{time:012x}{}", hex(&random::<8>()?)))
}

/// The digits of a ULID, by Crockford.
const DIGITS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// An id as the contract has it for what is no record: also in the order of
/// time.
pub fn ulid(now: DateTime<Utc>) -> Result<String> {
    let time = u128::try_from(now.timestamp_millis())?;
    let chance = random::<10>()?;
    let bits = chance
        .iter()
        .fold(time, |bits, byte| bits << 8 | u128::from(*byte));
    let digit = |at: u32| char::from(DIGITS[(bits >> (5 * at) & 31) as usize]);
    Ok((0..26).rev().map(digit).collect())
}

/// A credential with 256 random bits.
pub fn credential() -> Result<String> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

/// SHA-256 is enough for a value with this much chance in it.
pub fn hash(value: &str) -> Vec<u8> {
    digest(&SHA256, value.as_bytes()).as_ref().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The time of the example in the specification of ULID.
    #[test]
    fn a_ulid_begins_with_its_time() {
        let now = DateTime::from_timestamp_millis(1_469_918_176_385).unwrap();
        let (one, two) = (ulid(now).unwrap(), ulid(now).unwrap());
        assert_eq!((one.len(), &one[..10]), (26, "01ARYZ6S41"));
        assert_eq!(&two[..10], "01ARYZ6S41");
        assert_ne!(one, two);
    }
}
